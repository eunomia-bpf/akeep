# Changelog

All notable changes are documented here. Akeep follows Semantic Versioning.

## [Unreleased]

## [0.3.0] - 2027-01-02

### Added

- OMP (`oh-my-pi`) provider (`PI_CODING_AGENT_DIR` / `OMP_HOME` / `~/.omp/agent`)
  archiving `sessions/`, `terminal-sessions/`, `blobs/`, `history.db`,
  `history.jsonl`, and `sessions.jsonl` while excluding credential-bearing
  `agent.db` and runtime caches.
- OpenClaw provider (`OPENCLAW_HOME` / `OPENCLAW_STATE_DIR` / `~/.openclaw`)
  archiving `agents/*/sessions`, `memory/*.sqlite`, and `cron/runs` while
  excluding credentials, device identities, `state/`, and `agents/*/agent`.
- Custom session directory support (`Provider::Custom`, repeatable
  `akeep init --extra-dir DIRECTORY`, `[sources].extra_dirs`, and
  `AKEEP_EXTRA_DIRS`) with automatic build/cache directory pruning, credential
  filename exclusion, and SQLite online-backup snapshots.
- Dynamic Codex SQLite discovery (`state_*.sqlite`, `logs_*.sqlite`,
  `goals_*.sqlite`, `memories_*.sqlite`, `thread_history_*.sqlite`).
- Daily systemd user timer cadence via `akeep schedule install --daily` in
  addition to `--weekly`.
- Static Linux musl release archives (`x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`) for distribution-independent installation.
- AgentSight provider for weekly `~/.agentsight/monitor/monitor-*.db` databases,
  with SQLite online-backup snapshots for live WAL databases and a privacy-safe
  per-commit `agentsight/activity-summary.json` rollup.
- Activity summary schema v2: downsampled activity time series (with concurrent
  sessions by agent type), capped per-session rows with a gap-free CPU shape,
  and a ranked program histogram from process sample basenames. Existing v1
  aggregate fields are preserved; `schema_parts` reports which tables were
  actually readable so “no activity” is distinct from “could not read it”.
  Per-session `cpu_shape` uses natural window count when shorter than the
  downsample target (no zero-padding) so sparklines stay faithful.

## [0.2.0] - 2026-08-01

### Added

- A formal Git remote backend for private GitHub Repos and other Git servers,
  using the installed Git CLI and existing SSH or credential-helper setup.
- Existing-vault adoption from a second client, private local cache
  rehydration, dedicated branches, and one Git commit per Akeep snapshot.
- End-to-end tests for remote recovery, second-client setup, rejected pushes,
  retry safety, and concurrent remote advances.

### Changed

- Cloud-backup documentation now names AWS S3, Cloudflare R2, and GitHub Repo
  targets explicitly and explains when object storage is a better fit than Git.
- Git-backed status checks reserve cache space and warn when a GitHub archive
  exceeds the host's recommended repository size.

## [0.1.0] - 2026-08-01

### Added

- Stable crates.io installation through `cargo install akeep`.
- Automatic publication of new Cargo versions after the complete `main` CI
  suite succeeds.
- Explicit Cloudflare R2 setup through the S3-compatible endpoint path.

### Changed

- Bounded streaming commits, integrity checks, recovery, and S3 batch uploads
  reduce the observed real-workload peak from 23.6 GiB to about 243 MiB while
  preserving the archive format.
- Product documentation now presents the implemented backup and recovery loop
  as ready for daily use and keeps optional managed storage open for the future.
- The unversioned installer resolves the latest stable GitHub Release.

### Removed

- The non-core `index`, `search`, and `export` commands. Backup, recovery,
  migration, and semantic handoff remain supported.

## [0.1.0-alpha.1] - 2026-07-31

### Added

- Git-like agent-history commits with optional messages, parent links, `HEAD`
  and `HEAD~N` references, plus `log`, `diff`, and scratch `checkout`.
- Manifest-only file/provider diffs with human, name-only, and JSON output.
- Exact local/S3-to-local repository cloning with per-object transport checks,
  incomplete markers, and a directly usable bundled configuration.
- Five-provider discovery and credential-aware exclusions.
- Consistent SQLite snapshots for live agent databases.
- Incremental fixed-chunk archives with BLAKE3, zstd, and cross-snapshot
  deduplication.
- Local filesystem and S3-compatible targets.
- Optional age X25519 client-side encryption; plaintext remains supported.
- Versioned manifests, quick/full integrity receipts, safe scratch recovery,
  and machine-readable reports.
- Linux systemd user scheduling.
- Provider-scoped recovery drills for machines without enough scratch space for
  an entire commit.
- Rebuildable local Claude Code/Codex FTS search, exact JSON export, readable
  Markdown export, and reviewed semantic handoff bundles.
- Fault-injection, concurrent-WAL, remote interruption, and scale tests.
- Bounded cross-file archive concurrency with per-object coordination, keeping
  large multi-provider first backups practical without unbounded memory.
- Bounded parallel full integrity checks and scratch recovery, including ordered
  reconstruction and hash checks for multi-chunk files.
- Native `CLAUDE_CONFIG_DIR` discovery with a backwards-compatible
  `CLAUDE_HOME` alias.
- Early private staging for rotating shell/task state, preventing an active
  provider from deleting a discovered file during a long first backup.
- Four-worker bounded commit/fsck/checkout execution with RAM, CPU, and disk
  preflight reporting.
- Bounded S3 object staging and recursive batch uploads, replacing one AWS CLI
  process per new content object without changing the archive format.
- Native Linux x86_64/ARM64 and macOS Intel/Apple Silicon release archives,
  checksums, provenance attestations, and public-artifact install smoke tests.

### Changed

- The pre-alpha CLI now uses the clean command set `status`, `commit`, `log`,
  `fsck`, and `checkout`. The former command names are not retained as aliases.
  Re-run `akeep schedule install --weekly` after upgrading so an existing
  generated timer invokes `commit`.
- Product positioning now leads with privacy-first version history for agents;
  integrity checks and exact recovery remain core mechanisms.

[Unreleased]: https://github.com/eunomia-bpf/akeep/compare/v0.3.0...HEAD
[0.3.0]: https://github.com/eunomia-bpf/akeep/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/eunomia-bpf/akeep/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/eunomia-bpf/akeep/compare/v0.1.0-alpha.1...v0.1.0
[0.1.0-alpha.1]: https://github.com/eunomia-bpf/akeep/releases/tag/v0.1.0-alpha.1
