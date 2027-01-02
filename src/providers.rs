use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::ValueEnum;
use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::config::Config;

#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
#[value(rename_all = "kebab-case")]
pub enum Provider {
    AgentSight,
    ClaudeCode,
    Codex,
    Custom,
    Grok,
    KimiCode,
    Omp,
    OpenClaw,
    OpenCode,
}

impl Provider {
    pub const ADAPTER_VERSION: u32 = 1;

    pub const ALL: [Self; 9] = [
        Self::AgentSight,
        Self::ClaudeCode,
        Self::Codex,
        Self::Custom,
        Self::Grok,
        Self::KimiCode,
        Self::Omp,
        Self::OpenClaw,
        Self::OpenCode,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::AgentSight => "agentsight",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Custom => "custom",
            Self::Grok => "grok",
            Self::KimiCode => "kimi-code",
            Self::Omp => "omp",
            Self::OpenClaw => "openclaw",
            Self::OpenCode => "opencode",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::AgentSight => "AgentSight",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex CLI",
            Self::Custom => "Custom Directories",
            Self::Grok => "Grok CLI",
            Self::KimiCode => "Kimi Code",
            Self::Omp => "OMP",
            Self::OpenClaw => "OpenClaw",
            Self::OpenCode => "OpenCode",
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.id())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    Directory,
    SnapshotDirectory,
    FilteredDirectory,
    File,
    Sqlite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CustomFileKind {
    Regular,
    Sqlite,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SourceItem {
    pub provider: Provider,
    pub kind: SourceKind,
    pub source_path: PathBuf,
    pub logical_path: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProviderSpec {
    pub provider: Provider,
    pub roots: Vec<PathBuf>,
    pub items: Vec<SourceItem>,
    pub excluded: Vec<PathBuf>,
}

pub fn specifications(config: &Config) -> Result<Vec<ProviderSpec>> {
    let base = BaseDirs::new().context("could not determine the user home directory")?;
    let home = base.home_dir();
    let xdg_data = base.data_local_dir();
    let xdg_state = state_home(home);

    let agentsight = configured_path(
        config.sources.agentsight_home.as_ref(),
        &["AGENTSIGHT_HOME"],
        home.join(".agentsight"),
    );
    let claude = configured_path(
        config.sources.claude_home.as_ref(),
        &["CLAUDE_CONFIG_DIR", "CLAUDE_HOME"],
        home.join(".claude"),
    );
    let codex = configured_path(
        config.sources.codex_home.as_ref(),
        &["CODEX_HOME"],
        home.join(".codex"),
    );
    let extra_dirs = configured_extra_dirs(&config.sources.extra_dirs);
    let grok = configured_path(
        config.sources.grok_home.as_ref(),
        &["GROK_HOME"],
        home.join(".grok"),
    );
    let kimi = configured_path(
        config.sources.kimi_home.as_ref(),
        &["KIMI_CODE_HOME"],
        home.join(".kimi-code"),
    );
    let omp = configured_omp_path(config.sources.omp_home.as_ref(), home);
    let openclaw = configured_path(
        config.sources.openclaw_home.as_ref(),
        &["OPENCLAW_HOME", "OPENCLAW_STATE_DIR"],
        home.join(".openclaw"),
    );
    let opencode_share = configured_path(
        config.sources.opencode_share.as_ref(),
        &["OPENCODE_SHARE_DIR"],
        xdg_data.join("opencode"),
    );
    let opencode_state = configured_path(
        config.sources.opencode_state.as_ref(),
        &["OPENCODE_STATE_DIR"],
        xdg_state.join("opencode"),
    );

    Ok(vec![
        agentsight_spec(agentsight),
        claude_spec(claude),
        codex_spec(codex),
        custom_spec(extra_dirs),
        grok_spec(grok),
        kimi_spec(kimi),
        omp_spec(omp),
        openclaw_spec(openclaw),
        opencode_spec(opencode_share, opencode_state),
    ])
}

fn configured_path(
    override_path: Option<&PathBuf>,
    env_names: &[&str],
    fallback: PathBuf,
) -> PathBuf {
    override_path
        .cloned()
        .or_else(|| {
            env_names.iter().find_map(|env_name| {
                env::var_os(env_name)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
        })
        .unwrap_or(fallback)
}

fn configured_omp_path(override_path: Option<&PathBuf>, home: &Path) -> PathBuf {
    if let Some(path) = override_path {
        return path.clone();
    }
    if let Some(path) = env::var_os("PI_CODING_AGENT_DIR").filter(|value| !value.is_empty()) {
        return PathBuf::from(path);
    }
    if let Some(path) = env::var_os("OMP_HOME").filter(|value| !value.is_empty()) {
        let root = PathBuf::from(path);
        let nested_agent = root.join("agent");
        if nested_agent.is_dir() && !root.join("sessions").is_dir() {
            return nested_agent;
        }
        return root;
    }
    home.join(".omp").join("agent")
}

fn configured_extra_dirs(override_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let raw = if !override_dirs.is_empty() {
        override_dirs.to_vec()
    } else if let Some(value) = env::var_os("AKEEP_EXTRA_DIRS") {
        env::split_paths(&value)
            .filter(|path| !path.as_os_str().is_empty() && path.is_absolute())
            .collect()
    } else {
        Vec::new()
    };

    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for path in raw {
        if seen.insert(path.clone()) {
            result.push(path);
        }
    }
    result
}

fn state_home(home: &Path) -> PathBuf {
    env::var_os("XDG_STATE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("state"))
}

fn item(provider: Provider, root: &Path, relative: &str, kind: SourceKind) -> SourceItem {
    SourceItem {
        provider,
        kind,
        source_path: root.join(relative),
        logical_path: format!("{}/{relative}", provider.id()),
    }
}

fn agentsight_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::AgentSight;
    let monitor_dir = root.join("monitor");
    let mut items = Vec::new();
    if let Ok(entries) = fs::read_dir(&monitor_dir) {
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !is_monitor_db_name(name) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            names.push(name.to_string());
        }
        names.sort();
        for name in names {
            items.push(item(
                provider,
                &root,
                &format!("monitor/{name}"),
                SourceKind::Sqlite,
            ));
        }
    }

    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                "monitor/monitor.pid",
                "monitor/monitor.lock",
                "monitor/monitor.db-journal",
            ],
        ),
    }
}

/// Weekly AgentSight monitor databases: `monitor-YYYY-Www.db`.
/// Sidecars (`-wal`, `-shm`, `-journal`) and other non-durable files are excluded.
fn is_monitor_db_name(name: &str) -> bool {
    let Some(stem) = name.strip_prefix("monitor-") else {
        return false;
    };
    let Some(stem) = stem.strip_suffix(".db") else {
        return false;
    };
    !stem.is_empty()
        && !stem.contains('/')
        && !stem.contains('\\')
        && !name.ends_with("-journal")
        && !name.ends_with("-wal")
        && !name.ends_with("-shm")
}

fn claude_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::ClaudeCode;
    let mut items = Vec::new();
    for relative in ["projects", "sessions", "file-history", "plans", "commands"] {
        items.push(item(provider, &root, relative, SourceKind::Directory));
    }
    for relative in [
        "tasks",
        "todos",
        "shell-snapshots",
        "session-env",
        "backups",
    ] {
        items.push(item(
            provider,
            &root,
            relative,
            SourceKind::SnapshotDirectory,
        ));
    }
    items.push(item(provider, &root, "history.jsonl", SourceKind::File));

    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                ".credentials.json",
                "cache",
                "daemon",
                "debug",
                "downloads",
                "ide",
                "jobs",
                "paste-cache",
                "plugins",
                "settings.json",
                "settings.local.json",
                "statsig",
                "telemetry",
                "usage-data",
            ],
        ),
    }
}

fn codex_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::Codex;
    let mut items = Vec::new();
    items.push(item(provider, &root, "sessions", SourceKind::Directory));
    for relative in ["attachments", "memories", "shell_snapshots", "automations"] {
        items.push(item(
            provider,
            &root,
            relative,
            SourceKind::SnapshotDirectory,
        ));
    }
    for relative in ["history.jsonl", "session_index.jsonl"] {
        items.push(item(provider, &root, relative, SourceKind::File));
    }

    let mut sqlite_names: BTreeSet<String> = [
        "state_5.sqlite",
        "logs_2.sqlite",
        "goals_1.sqlite",
        "memories_1.sqlite",
        "thread_history_1.sqlite",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();

    if let Ok(entries) = fs::read_dir(&root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !is_codex_sqlite_name(name) {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_file() {
                sqlite_names.insert(name.to_string());
            }
        }
    }
    for name in sqlite_names {
        items.push(item(provider, &root, &name, SourceKind::Sqlite));
    }

    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                ".tmp",
                "app-server-control",
                "app-server-daemon",
                "auth.json",
                "cache",
                "config.toml",
                "log",
                "mcp-oauth-locks",
                "packages",
                "plugins",
                "research-keys",
                "tmp",
                "worktrees",
            ],
        ),
    }
}

fn is_codex_sqlite_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".sqlite") else {
        return false;
    };
    ["state_", "logs_", "goals_", "memories_", "thread_history_"]
        .iter()
        .any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                !suffix.is_empty()
                    && suffix
                        .chars()
                        .all(|character| character.is_ascii_alphanumeric() || character == '_')
            })
        })
}

fn custom_spec(extra_dirs: Vec<PathBuf>) -> ProviderSpec {
    let provider = Provider::Custom;
    let base_slugs: Vec<String> = extra_dirs.iter().map(|dir| custom_dir_slug(dir)).collect();
    let mut slug_counts: BTreeMap<String, usize> = BTreeMap::new();
    for slug in &base_slugs {
        *slug_counts.entry(slug.clone()).or_default() += 1;
    }

    let mut used_labels = BTreeSet::new();
    let mut items = Vec::with_capacity(extra_dirs.len());
    for (dir, base_slug) in extra_dirs.iter().zip(base_slugs) {
        let mut label = if slug_counts.get(&base_slug).copied().unwrap_or(0) > 1 {
            let digest = blake3::hash(dir.to_string_lossy().as_bytes()).to_hex();
            format!("{base_slug}-{}", &digest[..8])
        } else {
            base_slug
        };
        if !used_labels.insert(label.clone()) {
            let mut suffix = 2usize;
            loop {
                let candidate = format!("{label}-{suffix}");
                if used_labels.insert(candidate.clone()) {
                    label = candidate;
                    break;
                }
                suffix += 1;
            }
        }
        items.push(SourceItem {
            provider,
            kind: SourceKind::FilteredDirectory,
            source_path: dir.clone(),
            logical_path: format!("{}/{label}", provider.id()),
        });
    }

    ProviderSpec {
        provider,
        roots: extra_dirs,
        items,
        excluded: Vec::new(),
    }
}

fn custom_dir_slug(path: &Path) -> String {
    let raw = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("dir");
    let sanitized: String = raw
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = sanitized.trim_start_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        "dir".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Directory names pruned when scanning custom/extra session directories.
pub fn is_pruned_custom_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | "wt"
            | "worktrees"
            | "node_modules"
            | ".lake"
            | "target"
            | "cache"
            | "plugins"
            | "downloads"
            | "natives"
            | "bin"
            | "elan"
            | "rustup"
            | "cargo"
            | "kernel"
            | "browser"
            | "credentials"
            | "identity"
            | "devices"
            | "locks"
            | "logs"
            | "tmp"
            | ".tmp"
    ) || name.starts_with("plugins.persisted")
        || name.starts_with("actions-runner")
}

/// Filenames always excluded when scanning custom/extra session directories.
pub fn is_excluded_custom_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("auth")
        || lower.contains("credential")
        || lower.contains("token")
        || lower.contains("secret")
    {
        return true;
    }
    if lower.ends_with("-wal")
        || lower.ends_with("-shm")
        || lower.ends_with("-journal")
        || lower.ends_with(".lock")
        || lower.ends_with(".pid")
        || lower.ends_with(".tmp")
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
    {
        return true;
    }
    matches!(
        lower.as_str(),
        ".env"
            | "agent.db"
            | "models.db"
            | "openclaw-agent.sqlite"
            | "openclaw.sqlite"
            | "openclaw.json"
            | "id_rsa"
            | "id_ed25519"
    )
}

/// Classify a regular file inside a custom/extra session directory.
pub fn classify_custom_file(name: &str) -> Option<CustomFileKind> {
    if is_excluded_custom_filename(name) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".sqlite") || lower.ends_with(".sqlite3") || lower.ends_with(".db") {
        return Some(CustomFileKind::Sqlite);
    }
    if lower.ends_with(".jsonl")
        || matches!(
            lower.as_str(),
            "active_sessions.json" | "sessions.json" | "workspaces.json"
        )
        || lower.ends_with(".trajectory-path.json")
    {
        return Some(CustomFileKind::Regular);
    }
    None
}

fn grok_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::Grok;
    let items = vec![
        item(provider, &root, "sessions", SourceKind::Directory),
        item(provider, &root, "active_sessions.json", SourceKind::File),
        item(provider, &root, "worktrees.db", SourceKind::Sqlite),
    ];
    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                "auth.json",
                "auth.json.lock",
                "bin",
                "bundled",
                "downloads",
                "logs",
                "marketplace-cache",
                "memtrace",
                "relocations",
                "skills",
                "vendor",
            ],
        ),
    }
}

fn kimi_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::KimiCode;
    let items = vec![
        item(provider, &root, "sessions", SourceKind::Directory),
        item(provider, &root, "user-history", SourceKind::Directory),
        item(provider, &root, "session_index.jsonl", SourceKind::File),
        item(provider, &root, "workspaces.json", SourceKind::File),
    ];
    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                "credentials",
                "device_id",
                "logs",
                "oauth",
                "telemetry",
                "updates",
            ],
        ),
    }
}

fn omp_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::Omp;
    let items = vec![
        item(provider, &root, "sessions", SourceKind::Directory),
        item(provider, &root, "terminal-sessions", SourceKind::Directory),
        item(provider, &root, "blobs", SourceKind::Directory),
        item(provider, &root, "history.db", SourceKind::Sqlite),
        item(provider, &root, "history.jsonl", SourceKind::File),
        item(provider, &root, "sessions.jsonl", SourceKind::File),
    ];
    ProviderSpec {
        provider,
        roots: vec![root.clone()],
        items,
        excluded: paths(
            &root,
            &[
                "agent.db",
                "agent.db-wal",
                "agent.db-shm",
                "auth.json",
                "cache",
                "config.yml",
                "models.db",
                "models.yml",
            ],
        ),
    }
}

fn openclaw_spec(root: PathBuf) -> ProviderSpec {
    let provider = Provider::OpenClaw;
    let mut items = Vec::new();
    let mut excluded = paths(
        &root,
        &[
            "browser",
            "cache",
            "credentials",
            "delivery-queue",
            "devices",
            "exec-approvals.json",
            "identity",
            "locks",
            "logs",
            "openclaw.json",
            "state",
            "telegram",
        ],
    );

    let agents_dir = root.join("agents");
    if let Ok(entries) = fs::read_dir(&agents_dir) {
        let mut agent_names = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.is_empty() || name.starts_with('.') || name.contains('/') || name.contains('\\')
            {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() || !file_type.is_dir() {
                continue;
            }
            agent_names.push(name.to_string());
        }
        agent_names.sort();
        for agent_name in agent_names {
            excluded.push(root.join("agents").join(&agent_name).join("agent"));
            let sessions_path = root.join("agents").join(&agent_name).join("sessions");
            if let Ok(meta) = fs::symlink_metadata(&sessions_path) {
                if !meta.file_type().is_symlink() && meta.is_dir() {
                    items.push(item(
                        provider,
                        &root,
                        &format!("agents/{agent_name}/sessions"),
                        SourceKind::Directory,
                    ));
                }
            }
        }
    }

    let memory_dir = root.join("memory");
    if let Ok(entries) = fs::read_dir(&memory_dir) {
        let mut db_names = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if !(lower.ends_with(".sqlite")
                || lower.ends_with(".sqlite3")
                || lower.ends_with(".db"))
            {
                continue;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() || !file_type.is_file() {
                continue;
            }
            db_names.push(name.to_string());
        }
        db_names.sort();
        for name in db_names {
            items.push(item(
                provider,
                &root,
                &format!("memory/{name}"),
                SourceKind::Sqlite,
            ));
        }
    }

    items.push(item(
        provider,
        &root,
        "cron/runs",
        SourceKind::SnapshotDirectory,
    ));

    ProviderSpec {
        provider,
        roots: vec![root],
        items,
        excluded,
    }
}

fn opencode_spec(share: PathBuf, state: PathBuf) -> ProviderSpec {
    let provider = Provider::OpenCode;
    let items = vec![
        item(provider, &share, "opencode.db", SourceKind::Sqlite),
        item(provider, &share, "storage", SourceKind::Directory),
        item(provider, &state, "prompt-history.jsonl", SourceKind::File),
    ];
    let mut excluded = paths(
        &share,
        &[
            "auth.json",
            "bin",
            "log",
            "repos",
            "snapshot",
            "tool-output",
        ],
    );
    excluded.extend(paths(&state, &["locks", "model.json"]));
    ProviderSpec {
        provider,
        roots: vec![share, state],
        items,
        excluded,
    }
}

fn paths(root: &Path, relative: &[&str]) -> Vec<PathBuf> {
    relative.iter().map(|entry| root.join(entry)).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::DateTime;
    use uuid::Uuid;

    use super::*;
    use crate::config::{
        ArchiveConfig, EncryptionConfig, EncryptionMode, SourceOverrides, TargetConfig, VaultConfig,
    };

    #[test]
    fn overrides_all_provider_roots() {
        let mut config = sample_config();
        config.sources = SourceOverrides {
            agentsight_home: Some(PathBuf::from("/sources/agentsight")),
            claude_home: Some(PathBuf::from("/sources/claude")),
            codex_home: Some(PathBuf::from("/sources/codex")),
            grok_home: Some(PathBuf::from("/sources/grok")),
            kimi_home: Some(PathBuf::from("/sources/kimi")),
            omp_home: Some(PathBuf::from("/sources/omp/agent")),
            openclaw_home: Some(PathBuf::from("/sources/openclaw")),
            opencode_share: Some(PathBuf::from("/sources/opencode/share")),
            opencode_state: Some(PathBuf::from("/sources/opencode/state")),
            extra_dirs: vec![PathBuf::from("/sources/custom/sessions")],
        };

        let specs = specifications(&config).unwrap();
        assert_eq!(specs.len(), Provider::ALL.len());
        assert_eq!(specs[0].roots, vec![PathBuf::from("/sources/agentsight")]);
        assert_eq!(specs[1].roots, vec![PathBuf::from("/sources/claude")]);
        assert_eq!(
            specs[3].roots,
            vec![PathBuf::from("/sources/custom/sessions")]
        );
        assert_eq!(specs[6].roots, vec![PathBuf::from("/sources/omp/agent")]);
        assert_eq!(specs[7].roots, vec![PathBuf::from("/sources/openclaw")]);
        assert_eq!(
            specs[8].roots,
            vec![
                PathBuf::from("/sources/opencode/share"),
                PathBuf::from("/sources/opencode/state")
            ]
        );
    }

    #[test]
    fn never_includes_known_credentials() {
        let mut config = sample_config();
        config.sources.codex_home = Some(PathBuf::from("/sources/codex"));
        config.sources.omp_home = Some(PathBuf::from("/sources/omp/agent"));
        let specs = specifications(&config).unwrap();
        let codex = specs
            .iter()
            .find(|spec| spec.provider == Provider::Codex)
            .unwrap();
        assert!(
            codex
                .excluded
                .contains(&Path::new("/sources/codex/auth.json").to_path_buf())
        );
        assert!(
            codex
                .items
                .iter()
                .all(|entry| !entry.source_path.ends_with("auth.json"))
        );

        let omp = specs
            .iter()
            .find(|spec| spec.provider == Provider::Omp)
            .unwrap();
        assert!(
            omp.excluded
                .contains(&Path::new("/sources/omp/agent/agent.db").to_path_buf())
        );
        assert!(
            omp.items
                .iter()
                .all(|entry| !entry.source_path.ends_with("agent.db"))
        );
    }

    #[test]
    fn codex_discovers_thread_history_and_future_sqlite_versions() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("codex");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("state_6.sqlite"), b"sqlite").unwrap();
        fs::write(root.join("thread_history_1.sqlite"), b"sqlite").unwrap();
        fs::write(root.join("state_6.sqlite-wal"), b"wal").unwrap();
        fs::write(root.join("auth.sqlite"), b"secret").unwrap();

        let mut config = sample_config();
        config.sources.codex_home = Some(root);
        let specs = specifications(&config).unwrap();
        let codex = specs
            .iter()
            .find(|spec| spec.provider == Provider::Codex)
            .unwrap();
        let logical: Vec<_> = codex
            .items
            .iter()
            .map(|entry| entry.logical_path.as_str())
            .collect();
        assert!(logical.contains(&"codex/state_6.sqlite"));
        assert!(logical.contains(&"codex/thread_history_1.sqlite"));
        assert!(!logical.iter().any(|path| path.contains("auth.sqlite")));
        assert!(!logical.iter().any(|path| path.contains("-wal")));
    }

    #[test]
    fn openclaw_discovers_agent_sessions_and_memory_excluding_auth() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("openclaw");
        fs::create_dir_all(root.join("agents/main/sessions")).unwrap();
        fs::create_dir_all(root.join("agents/main/agent")).unwrap();
        fs::create_dir_all(root.join("memory")).unwrap();
        fs::create_dir_all(root.join("state")).unwrap();
        fs::write(root.join("memory/main.sqlite"), b"sqlite").unwrap();
        fs::write(root.join("memory/main.sqlite-wal"), b"wal").unwrap();
        fs::write(root.join("state/openclaw.sqlite"), b"auth").unwrap();
        fs::write(
            root.join("agents/main/agent/openclaw-agent.sqlite"),
            b"auth",
        )
        .unwrap();

        let mut config = sample_config();
        config.sources.openclaw_home = Some(root.clone());
        let specs = specifications(&config).unwrap();
        let openclaw = specs
            .iter()
            .find(|spec| spec.provider == Provider::OpenClaw)
            .unwrap();
        let logical: Vec<_> = openclaw
            .items
            .iter()
            .map(|entry| entry.logical_path.as_str())
            .collect();
        assert!(logical.contains(&"openclaw/agents/main/sessions"));
        assert!(logical.contains(&"openclaw/memory/main.sqlite"));
        assert!(logical.contains(&"openclaw/cron/runs"));
        assert!(
            !logical
                .iter()
                .any(|path| path.contains("openclaw-agent.sqlite"))
        );
        assert!(
            !logical
                .iter()
                .any(|path| path.contains("state/openclaw.sqlite"))
        );
        assert!(openclaw.excluded.contains(&root.join("agents/main/agent")));
        assert!(openclaw.excluded.contains(&root.join("state")));
    }

    #[test]
    fn custom_spec_disambiguates_duplicate_directory_basenames() {
        let mut config = sample_config();
        config.sources.extra_dirs = vec![
            PathBuf::from("/work/a/omp-sessions"),
            PathBuf::from("/work/b/omp-sessions"),
            PathBuf::from("/backup/current"),
        ];
        let specs = specifications(&config).unwrap();
        let custom = specs
            .iter()
            .find(|spec| spec.provider == Provider::Custom)
            .unwrap();
        assert_eq!(custom.items.len(), 3);
        assert_ne!(custom.items[0].logical_path, custom.items[1].logical_path);
        assert!(
            custom.items[0]
                .logical_path
                .starts_with("custom/omp-sessions-")
        );
        assert!(
            custom.items[1]
                .logical_path
                .starts_with("custom/omp-sessions-")
        );
        assert_eq!(custom.items[2].logical_path, "custom/current");
    }

    #[test]
    fn custom_file_classifier_prunes_and_excludes_secrets() {
        assert!(is_pruned_custom_dir("node_modules"));
        assert!(is_pruned_custom_dir("worktrees"));
        assert!(is_pruned_custom_dir("plugins.persisted.123"));
        assert!(is_pruned_custom_dir("actions-runner-1"));
        assert!(!is_pruned_custom_dir("omp-sessions"));

        assert_eq!(
            classify_custom_file("session-123.jsonl"),
            Some(CustomFileKind::Regular)
        );
        assert_eq!(
            classify_custom_file("state_5.sqlite"),
            Some(CustomFileKind::Sqlite)
        );
        assert_eq!(
            classify_custom_file("opencode.db"),
            Some(CustomFileKind::Sqlite)
        );
        assert_eq!(classify_custom_file("state_5.sqlite-wal"), None);
        assert_eq!(classify_custom_file("state_5.sqlite-shm"), None);
        assert_eq!(classify_custom_file("auth.json"), None);
        assert_eq!(classify_custom_file("credentials.jsonl"), None);
        assert_eq!(classify_custom_file("oauth_token.jsonl"), None);
        assert_eq!(classify_custom_file("agent.db"), None);
        assert_eq!(classify_custom_file("openclaw.sqlite"), None);
    }

    #[test]
    fn agentsight_discovers_weekly_monitor_dbs_and_excludes_pid() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("agentsight");
        let monitor = root.join("monitor");
        fs::create_dir_all(&monitor).unwrap();
        fs::write(monitor.join("monitor-2026-W25.db"), b"sqlite").unwrap();
        fs::write(monitor.join("monitor-2026-W26.db"), b"sqlite").unwrap();
        fs::write(monitor.join("monitor-2026-W25.db-wal"), b"wal").unwrap();
        fs::write(monitor.join("monitor-2026-W25.db-shm"), b"shm").unwrap();
        fs::write(monitor.join("monitor.pid"), b"1234").unwrap();
        fs::write(monitor.join("other.db"), b"nope").unwrap();

        let mut config = sample_config();
        config.sources.agentsight_home = Some(root.clone());
        let specs = specifications(&config).unwrap();
        let agentsight = specs
            .iter()
            .find(|spec| spec.provider == Provider::AgentSight)
            .unwrap();

        assert_eq!(agentsight.roots, vec![root.clone()]);
        assert_eq!(agentsight.items.len(), 2);
        assert_eq!(
            agentsight.items[0].logical_path,
            "agentsight/monitor/monitor-2026-W25.db"
        );
        assert_eq!(
            agentsight.items[1].logical_path,
            "agentsight/monitor/monitor-2026-W26.db"
        );
        assert!(
            agentsight
                .items
                .iter()
                .all(|item| item.kind == SourceKind::Sqlite)
        );
        assert!(agentsight.excluded.contains(&monitor.join("monitor.pid")));
        assert!(
            agentsight
                .items
                .iter()
                .all(|item| !item.source_path.ends_with("monitor.pid")
                    && !item.logical_path.contains("-wal")
                    && !item.logical_path.contains("-shm"))
        );
    }

    #[test]
    fn agentsight_absent_home_contributes_nothing() {
        let mut config = sample_config();
        config.sources.agentsight_home = Some(PathBuf::from("/missing/agentsight"));
        let specs = specifications(&config).unwrap();
        let agentsight = specs
            .iter()
            .find(|spec| spec.provider == Provider::AgentSight)
            .unwrap();
        assert!(agentsight.items.is_empty());
    }

    #[test]
    fn monitor_db_name_filter() {
        assert!(is_monitor_db_name("monitor-2026-W25.db"));
        assert!(!is_monitor_db_name("monitor-2026-W25.db-wal"));
        assert!(!is_monitor_db_name("monitor-2026-W25.db-shm"));
        assert!(!is_monitor_db_name("monitor-2026-W25.db-journal"));
        assert!(!is_monitor_db_name("monitor.pid"));
        assert!(!is_monitor_db_name("other.db"));
        assert!(!is_monitor_db_name("monitor-.db"));
    }

    fn sample_config() -> Config {
        Config {
            format_version: 1,
            vault: VaultConfig {
                id: Uuid::nil(),
                created_at: DateTime::from_timestamp(0, 0).unwrap(),
                state_path: PathBuf::from("/state"),
            },
            target: TargetConfig::Filesystem {
                path: PathBuf::from("/vault"),
            },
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
