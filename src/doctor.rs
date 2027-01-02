use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::config::{Config, TargetConfig};
use crate::crypto::CryptoContext;
use crate::providers::{
    CustomFileKind, Provider, ProviderSpec, SourceItem, SourceKind, classify_custom_file,
    is_pruned_custom_dir, specifications,
};
use crate::resources::{
    RESOURCE_RESERVE_BYTES, S3_UPLOAD_BATCH_BYTES, archive_workers, available_disk_bytes,
    available_memory_bytes, cpu_threads, estimated_peak_memory_bytes,
};
use crate::scheduler;
use crate::storage::Storage;

pub const DOCTOR_REPORT_VERSION: u32 = 3;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DoctorReport {
    pub report_version: u32,
    pub healthy: bool,
    pub config_path: PathBuf,
    pub target: String,
    pub storage_versioning: Option<String>,
    pub scheduler_installed: Option<bool>,
    pub encryption_mode: String,
    pub resources: ResourceReport,
    pub providers: Vec<ProviderInventory>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceReport {
    pub cpu_threads: u64,
    pub archive_workers: u64,
    pub estimated_peak_memory_bytes: u64,
    pub available_memory_bytes: Option<u64>,
    pub staging_required_bytes: u64,
    pub staging_available_bytes: Option<u64>,
    pub target_available_bytes: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProviderInventory {
    pub provider: Provider,
    pub display_name: String,
    pub present: bool,
    pub file_count: u64,
    pub logical_bytes: u64,
    pub skipped_symlinks: u64,
    pub items: Vec<ItemInventory>,
    pub excluded_paths: Vec<PathBuf>,
    pub errors: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ItemInventory {
    pub source_path: PathBuf,
    pub logical_path: String,
    pub exists: bool,
    pub file_count: u64,
    pub logical_bytes: u64,
    pub largest_file_bytes: u64,
    pub skipped_symlinks: u64,
    pub errors: Vec<String>,
    #[serde(skip)]
    pub staging_bytes: u64,
}

pub fn inspect(config_path: &Path, config: &Config) -> DoctorReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut storage_versioning = None;
    let scheduler_installed = if cfg!(target_os = "linux") {
        match scheduler::is_installed(config) {
            Ok(installed) => Some(installed),
            Err(error) => {
                warnings.push(format!("could not inspect scheduler state: {error:#}"));
                None
            }
        }
    } else {
        None
    };

    if !config.vault.state_path.is_dir() {
        errors.push(format!(
            "vault state path is not a directory: {}",
            config.vault.state_path.display()
        ));
    }
    let target = match &config.target {
        TargetConfig::Filesystem { path } => {
            if !path.is_dir() {
                errors.push(format!(
                    "vault target is not a directory: {}",
                    path.display()
                ));
            }
            path.display().to_string()
        }
        TargetConfig::S3 { bucket, prefix, .. } => {
            match Storage::from_config(&config.target, &config.vault.state_path) {
                Ok(storage) => {
                    if let Err(error) = storage.check_readable() {
                        errors.push(format!("remote vault target is not readable: {error:#}"));
                    } else {
                        match storage.versioning_status() {
                            Ok(status) => {
                                storage_versioning = status;
                                if storage_versioning.as_deref() != Some("Enabled") {
                                    warnings.push(
                                        "S3 bucket versioning is not enabled; remote overwrites have less protection"
                                            .to_string(),
                                    );
                                }
                            }
                            Err(error) => warnings
                                .push(format!("could not check S3 bucket versioning: {error:#}")),
                        }
                    }
                }
                Err(error) => {
                    errors.push(format!("remote vault target is not readable: {error:#}"));
                }
            }
            if config.encryption.mode == crate::config::EncryptionMode::None {
                warnings.push(
                    "remote vault is not client-side encrypted; the storage operator can read archived content"
                        .to_string(),
                );
            }
            format!("s3://{bucket}/{prefix}/")
        }
        TargetConfig::Git {
            repository, branch, ..
        } => {
            match Storage::from_config(&config.target, &config.vault.state_path) {
                Ok(storage) => {
                    if let Err(error) = storage.check_readable() {
                        errors.push(format!("Git vault target is not readable: {error:#}"));
                    }
                }
                Err(error) => errors.push(format!("Git vault target is not readable: {error:#}")),
            }
            if config.encryption.mode == crate::config::EncryptionMode::None {
                warnings.push(
                    "remote vault is not client-side encrypted; the Git host can read archived content"
                        .to_string(),
                );
            }
            crate::storage::git_target_description(repository, branch)
        }
    };
    if let Err(error) = CryptoContext::from_config(&config.encryption) {
        errors.push(format!("encryption configuration is not usable: {error:#}"));
    }

    let specs = match specifications(config) {
        Ok(specs) => specs,
        Err(error) => {
            errors.push(format!("could not resolve provider paths: {error:#}"));
            Vec::new()
        }
    };

    for spec in &specs {
        for root in &spec.roots {
            if let TargetConfig::Filesystem { path } = &config.target {
                if paths_overlap(path, root) {
                    errors.push(format!(
                        "vault target {} overlaps provider root {}; choose a separate target",
                        path.display(),
                        root.display()
                    ));
                }
            }
            if paths_overlap(&config.vault.state_path, root) {
                errors.push(format!(
                    "vault state path {} overlaps provider root {}; choose a separate state path",
                    config.vault.state_path.display(),
                    root.display()
                ));
            }
        }
    }

    let providers: Vec<_> = specs.iter().map(inventory).collect();
    if providers.iter().all(|provider| !provider.present) {
        warnings.push("no supported provider data was discovered".to_string());
    }
    for provider in &providers {
        if provider.skipped_symlinks > 0 {
            warnings.push(format!(
                "{}: skipped {} symlink(s)",
                provider.provider, provider.skipped_symlinks
            ));
        }
        errors.extend(
            provider
                .errors
                .iter()
                .map(|error| format!("{}: {error}", provider.provider)),
        );
    }

    let logical_bytes: u64 = providers
        .iter()
        .map(|provider| provider.logical_bytes)
        .sum();
    let largest_file_bytes = providers
        .iter()
        .flat_map(|provider| &provider.items)
        .map(|item| item.largest_file_bytes)
        .max()
        .unwrap_or(0);
    let snapshot_staging_bytes = specs
        .iter()
        .zip(&providers)
        .flat_map(|(spec, provider)| spec.items.iter().zip(&provider.items))
        .map(|(item, inventory)| match item.kind {
            SourceKind::SnapshotDirectory | SourceKind::Sqlite => inventory.logical_bytes,
            SourceKind::FilteredDirectory => inventory.staging_bytes,
            SourceKind::Directory | SourceKind::File => 0,
        })
        .sum::<u64>();
    let upload_staging_bytes = match &config.target {
        TargetConfig::S3 { .. } => S3_UPLOAD_BATCH_BYTES.max(largest_file_bytes),
        TargetConfig::Git { repository, .. } => {
            if repository.contains("github.com") && logical_bytes > 1024 * 1024 * 1024 {
                warnings.push(
                    "GitHub recommends keeping repositories below 1 GiB; use S3/R2 for large histories"
                        .to_string(),
                );
            }
            logical_bytes.saturating_mul(2)
        }
        TargetConfig::Filesystem { .. } => 0,
    };
    let staging_required_bytes = snapshot_staging_bytes
        .saturating_add(upload_staging_bytes)
        .saturating_add(RESOURCE_RESERVE_BYTES);
    let staging_available_bytes = match available_disk_bytes(&config.vault.state_path) {
        Ok(available) => {
            if available < staging_required_bytes {
                errors.push(format!(
                    "vault staging has {} available but needs at least {} for snapshots, bounded uploads, and safety reserve",
                    human_bytes(available),
                    human_bytes(staging_required_bytes)
                ));
            }
            Some(available)
        }
        Err(error) => {
            errors.push(format!("could not inspect vault staging space: {error:#}"));
            None
        }
    };
    let target_available_bytes = if let TargetConfig::Filesystem { path } = &config.target {
        match available_disk_bytes(path) {
            Ok(available) => {
                if available < RESOURCE_RESERVE_BYTES {
                    errors.push(format!(
                        "filesystem target has only {} available; keep at least {} free",
                        human_bytes(available),
                        human_bytes(RESOURCE_RESERVE_BYTES)
                    ));
                } else if available < logical_bytes {
                    warnings.push(format!(
                        "filesystem target has {} available for {} of logical input; incompressible first commits may exhaust it",
                        human_bytes(available),
                        human_bytes(logical_bytes)
                    ));
                }
                Some(available)
            }
            Err(error) => {
                errors.push(format!("could not inspect target free space: {error:#}"));
                None
            }
        }
    } else {
        None
    };
    let estimated_peak_memory_bytes = estimated_peak_memory_bytes(config);
    let available_memory_bytes = available_memory_bytes();
    if available_memory_bytes.is_some_and(|available| {
        available < estimated_peak_memory_bytes.saturating_add(RESOURCE_RESERVE_BYTES)
    }) {
        errors.push(format!(
            "only {} memory is available; the configured archive plan needs about {} plus a {} safety reserve",
            human_bytes(available_memory_bytes.unwrap_or_default()),
            human_bytes(estimated_peak_memory_bytes),
            human_bytes(RESOURCE_RESERVE_BYTES)
        ));
    }
    if config
        .archive
        .workers
        .is_some_and(|workers| workers > cpu_threads())
    {
        warnings.push(format!(
            "archive.workers exceeds the {} available CPU threads and will be capped",
            cpu_threads()
        ));
    }
    let resources = ResourceReport {
        cpu_threads: cpu_threads() as u64,
        archive_workers: archive_workers(config) as u64,
        estimated_peak_memory_bytes,
        available_memory_bytes,
        staging_required_bytes,
        staging_available_bytes,
        target_available_bytes,
    };

    DoctorReport {
        report_version: DOCTOR_REPORT_VERSION,
        healthy: errors.is_empty(),
        config_path: config_path.to_path_buf(),
        target,
        storage_versioning,
        scheduler_installed,
        encryption_mode: config.encryption.mode.to_string(),
        resources,
        providers,
        warnings,
        errors,
    }
}

pub fn print_human(report: &DoctorReport) {
    println!("Akeep status");
    println!("Config: {}", report.config_path.display());
    println!("Target: {}", report.target);
    if let Some(status) = &report.storage_versioning {
        println!("Bucket versioning: {status}");
    }
    if let Some(installed) = report.scheduler_installed {
        println!(
            "Automatic schedule: {}",
            if installed {
                "installed"
            } else {
                "not installed"
            }
        );
    }
    println!("Encryption: {}", report.encryption_mode);
    println!(
        "Resources: {} worker(s) / {} CPU threads, estimated peak memory {}",
        report.resources.archive_workers,
        report.resources.cpu_threads,
        human_bytes(report.resources.estimated_peak_memory_bytes)
    );
    if let Some(available) = report.resources.available_memory_bytes {
        println!("Available memory: {}", human_bytes(available));
    }
    if let Some(available) = report.resources.staging_available_bytes {
        println!(
            "Staging space: {} available / {} required",
            human_bytes(available),
            human_bytes(report.resources.staging_required_bytes)
        );
    }
    println!("Providers:");
    for provider in &report.providers {
        let status = if provider.present {
            "present"
        } else {
            "not found"
        };
        println!(
            "  {:<12} {:<9} {:>8} files  {:>10}",
            provider.provider,
            status,
            provider.file_count,
            human_bytes(provider.logical_bytes)
        );
        for error in &provider.errors {
            println!("    error: {error}");
        }
    }
    for warning in &report.warnings {
        println!("Warning: {warning}");
    }
    for error in &report.errors {
        println!("Error: {error}");
    }
    println!(
        "Result: {}",
        if report.healthy { "ready" } else { "not ready" }
    );
}

fn inventory(spec: &ProviderSpec) -> ProviderInventory {
    let items: Vec<_> = spec.items.iter().map(inventory_item).collect();
    let errors: Vec<_> = items
        .iter()
        .flat_map(|item| item.errors.iter().cloned())
        .collect();
    ProviderInventory {
        provider: spec.provider,
        display_name: spec.provider.display_name().to_string(),
        present: items.iter().any(|item| item.exists),
        file_count: items.iter().map(|item| item.file_count).sum(),
        logical_bytes: items.iter().map(|item| item.logical_bytes).sum(),
        skipped_symlinks: items.iter().map(|item| item.skipped_symlinks).sum(),
        items,
        excluded_paths: spec.excluded.clone(),
        errors,
    }
}

fn inventory_item(item: &SourceItem) -> ItemInventory {
    if !item.source_path.exists() {
        return ItemInventory {
            source_path: item.source_path.clone(),
            logical_path: item.logical_path.clone(),
            exists: false,
            file_count: 0,
            logical_bytes: 0,
            largest_file_bytes: 0,
            skipped_symlinks: 0,
            errors: Vec::new(),
            staging_bytes: 0,
        };
    }

    match fs::symlink_metadata(&item.source_path) {
        Ok(metadata) if metadata.file_type().is_symlink() => ItemInventory {
            source_path: item.source_path.clone(),
            logical_path: item.logical_path.clone(),
            exists: true,
            file_count: 0,
            logical_bytes: 0,
            largest_file_bytes: 0,
            skipped_symlinks: 1,
            errors: vec!["top-level source is a symlink; refusing to follow it".to_string()],
            staging_bytes: 0,
        },
        Ok(metadata) if metadata.is_file() => ItemInventory {
            source_path: item.source_path.clone(),
            logical_path: item.logical_path.clone(),
            exists: true,
            file_count: 1,
            logical_bytes: metadata.len(),
            largest_file_bytes: metadata.len(),
            skipped_symlinks: 0,
            errors: Vec::new(),
            staging_bytes: 0,
        },
        Ok(metadata) if metadata.is_dir() => {
            if item.kind == SourceKind::FilteredDirectory {
                inventory_filtered_directory(item)
            } else {
                inventory_directory(item)
            }
        }
        Ok(_) => ItemInventory {
            source_path: item.source_path.clone(),
            logical_path: item.logical_path.clone(),
            exists: true,
            file_count: 0,
            logical_bytes: 0,
            largest_file_bytes: 0,
            skipped_symlinks: 0,
            errors: vec!["source is neither a regular file nor a directory".to_string()],
            staging_bytes: 0,
        },
        Err(error) => ItemInventory {
            source_path: item.source_path.clone(),
            logical_path: item.logical_path.clone(),
            exists: true,
            file_count: 0,
            logical_bytes: 0,
            largest_file_bytes: 0,
            skipped_symlinks: 0,
            errors: vec![format!("could not inspect source: {error}")],
            staging_bytes: 0,
        },
    }
}

fn inventory_directory(item: &SourceItem) -> ItemInventory {
    let mut file_count = 0;
    let mut logical_bytes = 0;
    let mut skipped_symlinks = 0;
    let mut largest_file_bytes = 0;
    let mut errors = Vec::new();

    for entry in WalkDir::new(&item.source_path).follow_links(false) {
        match entry {
            Ok(entry) if entry.file_type().is_file() => match entry.metadata() {
                Ok(metadata) => {
                    file_count += 1;
                    logical_bytes += metadata.len();
                    largest_file_bytes = largest_file_bytes.max(metadata.len());
                }
                Err(error) => errors.push(format!("{}: {error}", entry.path().display())),
            },
            Ok(entry) if entry.file_type().is_symlink() => {
                skipped_symlinks += 1;
            }
            Ok(_) => {}
            Err(error) => errors.push(error.to_string()),
        }
    }

    ItemInventory {
        source_path: item.source_path.clone(),
        logical_path: item.logical_path.clone(),
        exists: true,
        file_count,
        logical_bytes,
        largest_file_bytes,
        skipped_symlinks,
        errors,
        staging_bytes: 0,
    }
}

fn inventory_filtered_directory(item: &SourceItem) -> ItemInventory {
    let mut file_count = 0;
    let mut logical_bytes = 0;
    let mut skipped_symlinks = 0;
    let mut largest_file_bytes = 0;
    let mut staging_bytes = 0u64;
    let mut errors = Vec::new();

    let walker = WalkDir::new(&item.source_path)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            if entry.file_type().is_dir() {
                return !entry.file_name().to_str().is_some_and(is_pruned_custom_dir);
            }
            true
        });

    for entry in walker {
        match entry {
            Ok(entry) if entry.file_type().is_symlink() => {
                skipped_symlinks += 1;
            }
            Ok(entry) if entry.file_type().is_file() => {
                let Some(file_name) = entry.file_name().to_str() else {
                    continue;
                };
                let Some(kind) = classify_custom_file(file_name) else {
                    continue;
                };
                match entry.metadata() {
                    Ok(metadata) => {
                        file_count += 1;
                        logical_bytes += metadata.len();
                        largest_file_bytes = largest_file_bytes.max(metadata.len());
                        if kind == CustomFileKind::Sqlite {
                            staging_bytes = staging_bytes.saturating_add(metadata.len());
                        }
                    }
                    Err(error) => errors.push(format!("{}: {error}", entry.path().display())),
                }
            }
            Ok(_) => {}
            Err(error) => errors.push(error.to_string()),
        }
    }

    ItemInventory {
        source_path: item.source_path.clone(),
        logical_path: item.logical_path.clone(),
        exists: true,
        file_count,
        logical_bytes,
        largest_file_bytes,
        skipped_symlinks,
        errors,
        staging_bytes,
    }
}

fn paths_overlap(left: &Path, right: &Path) -> bool {
    let left = resolve_for_overlap(left);
    let right = resolve_for_overlap(right);
    left.starts_with(&right) || right.starts_with(&left)
}

fn resolve_for_overlap(path: &Path) -> PathBuf {
    if let Ok(resolved) = fs::canonicalize(path) {
        return resolved;
    }

    let mut missing = Vec::new();
    let mut ancestor = path;
    while let (Some(name), Some(parent)) = (ancestor.file_name(), ancestor.parent()) {
        missing.push(name.to_os_string());
        ancestor = parent;
        if let Ok(mut resolved) = fs::canonicalize(ancestor) {
            for component in missing.iter().rev() {
                resolved.push(component);
            }
            return resolved;
        }
    }
    path.to_path_buf()
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use chrono::DateTime;
    use tempfile::TempDir;
    use uuid::Uuid;

    use super::*;
    use crate::config::{
        ArchiveConfig, EncryptionConfig, EncryptionMode, SourceOverrides, TargetConfig, VaultConfig,
    };

    #[test]
    fn discovers_overridden_provider_content() {
        let temp = TempDir::new().unwrap();
        let claude = temp.path().join("claude");
        let target = temp.path().join("vault");
        fs::create_dir_all(claude.join("projects/demo")).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(claude.join("projects/demo/session.jsonl"), b"hello").unwrap();

        let mut config = sample_config(target);
        config.sources.agentsight_home = Some(temp.path().join("missing-agentsight"));
        config.sources.claude_home = Some(claude);
        config.sources.codex_home = Some(temp.path().join("missing-codex"));
        config.sources.grok_home = Some(temp.path().join("missing-grok"));
        config.sources.kimi_home = Some(temp.path().join("missing-kimi"));
        config.sources.omp_home = Some(temp.path().join("missing-omp"));
        config.sources.openclaw_home = Some(temp.path().join("missing-openclaw"));
        config.sources.opencode_share = Some(temp.path().join("missing-opencode-share"));
        config.sources.opencode_state = Some(temp.path().join("missing-opencode-state"));

        let report = inspect(Path::new("/config.toml"), &config);
        assert!(report.healthy);
        let claude = report
            .providers
            .iter()
            .find(|entry| entry.provider == Provider::ClaudeCode)
            .unwrap();
        assert!(claude.present);
        assert_eq!(claude.file_count, 1);
        assert_eq!(claude.logical_bytes, 5);
        assert!(
            report
                .providers
                .iter()
                .filter(|entry| entry.provider != Provider::ClaudeCode)
                .all(|entry| !entry.present)
        );
    }

    #[test]
    fn rejects_a_vault_inside_a_provider_root() {
        let temp = TempDir::new().unwrap();
        let claude = temp.path().join("claude");
        let target = claude.join("vault");
        fs::create_dir_all(&target).unwrap();
        let mut config = sample_config(target);
        config.sources.agentsight_home = Some(temp.path().join("missing-agentsight"));
        config.sources.claude_home = Some(claude);
        config.sources.codex_home = Some(temp.path().join("missing-codex"));
        config.sources.grok_home = Some(temp.path().join("missing-grok"));
        config.sources.kimi_home = Some(temp.path().join("missing-kimi"));
        config.sources.omp_home = Some(temp.path().join("missing-omp"));
        config.sources.openclaw_home = Some(temp.path().join("missing-openclaw"));
        config.sources.opencode_share = Some(temp.path().join("missing-opencode-share"));
        config.sources.opencode_state = Some(temp.path().join("missing-opencode-state"));

        let report = inspect(Path::new("/config.toml"), &config);
        assert!(!report.healthy);
        assert!(
            report
                .errors
                .iter()
                .any(|error| error.contains("overlaps provider root"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn overlap_check_resolves_symlinked_parent_aliases() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new().unwrap();
        let real = temp.path().join("real");
        let alias = temp.path().join("alias");
        fs::create_dir_all(real.join("provider/vault")).unwrap();
        symlink(&real, &alias).unwrap();

        assert!(paths_overlap(
            &real.join("provider/vault"),
            &alias.join("provider")
        ));
        assert!(paths_overlap(
            &real.join("provider/future-vault"),
            &alias.join("provider")
        ));
    }

    fn sample_config(target: PathBuf) -> Config {
        let state_path = target.with_extension("state");
        fs::create_dir_all(&state_path).unwrap();
        Config {
            format_version: 1,
            vault: VaultConfig {
                id: Uuid::nil(),
                created_at: DateTime::from_timestamp(0, 0).unwrap(),
                state_path,
            },
            target: TargetConfig::Filesystem { path: target },
            archive: ArchiveConfig {
                chunk_size: 1024,
                compression_level: 3,
                workers: None,
            },
            encryption: EncryptionConfig {
                mode: EncryptionMode::None,
                recipient: None,
                identity_file: None,
            },
            sources: SourceOverrides::default(),
        }
    }
}
