# Configuration and operations

Akeep writes a private TOML configuration at
`~/.config/akeep/config.toml` by default. Pass `--config FILE` before the
subcommand to operate another vault. Paths created by Akeep use mode 0700 for
directories and 0600 for sensitive files on Unix.

## Local vault

```console
akeep init
# or
akeep init --target /mnt/backup/akeep
```

The default archive is `~/.local/share/akeep/vaults/default`. A small state
directory beside the archive holds only locks and temporary SQLite snapshots.
Do not place either path inside a provider directory.

## S3-compatible vault

AWS CLI v2 must be installed and able to access the bucket:

```console
aws s3api list-objects-v2 --bucket my-backups --max-keys 1
akeep init \
  --s3-bucket my-backups \
  --s3-prefix akeep/workstation \
  --aws-region us-west-2 \
  --aws-profile backup
```

At initialization, Akeep resolves and stores the absolute AWS CLI executable so
scheduled jobs do not depend on an interactive shell's `PATH`. Use
`--aws-cli /absolute/path/to/aws` to choose it explicitly and
`--s3-endpoint-url URL` for a compatible service.

[Cloudflare R2](https://developers.cloudflare.com/r2/api/s3/api/) is available
through its S3-compatible endpoint. Configure an AWS CLI profile with the R2
access key, secret, and region `auto`, then run:

```console
akeep init \
  --s3-bucket my-r2-bucket \
  --s3-prefix akeep/my-machine \
  --aws-profile r2 \
  --s3-endpoint-url https://ACCOUNT_ID.r2.cloudflarestorage.com \
  --encryption age
```

Every vault needs its own prefix. Akeep never deletes remote objects. Bucket
versioning is recommended because `refs/latest` is intentionally updated after
each complete manifest; `akeep status` reports the versioning state when the
account can read it.

## Git vault

Create an empty private GitHub Repo or another writable Git remote, then use a
dedicated branch (the default is `akeep`):

```console
akeep init \
  --git-repository git@github.com:OWNER/agent-history.git \
  --git-branch akeep \
  --encryption age
```

At initialization, Akeep resolves and stores the absolute Git executable. Use
`--git-cli /absolute/path/to/git` to override it. Authentication remains with
Git: use an SSH agent or an HTTPS credential helper, and do not embed access
tokens in the repository URL.

The selected branch may already contain unrelated files; Akeep owns only its
`repository/` directory. It keeps a private local checkout in the vault state
directory, fetches before every operation, and performs one push for each
completed Akeep snapshot. A non-fast-forward update or rejected push leaves the
remote's previous complete snapshot intact. The branch is single-writer: retry
after another client advances it.

To connect another machine, repeat `akeep init --git-repository ...` with the
same branch. Akeep adopts the existing vault ID. An encrypted vault also needs
`--encryption age --age-identity-file FILE`, where `FILE` is a separately
transferred recovery identity.

Git stores both a working tree and Git objects locally, so `akeep status`
reserves up to twice the discovered logical input in the state-directory disk
preflight. GitHub recommends repositories below 1 GB and enforces a 2 GB push
limit; prefer S3/R2 for large or rapidly growing archives. See GitHub's
[repository limits](https://docs.github.com/en/repositories/creating-and-managing-repositories/repository-limits).

## Encryption

Encryption is a vault-level choice:

```console
# Default: no client-side encryption
akeep init

# Client-side authenticated age encryption
akeep init --encryption age
```

Age mode generates an X25519 recovery identity beside the configuration unless
`--age-identity-file FILE` selects an existing identity. Copy that file to a
separate password manager, encrypted removable disk, or offline backup. Losing
every copy makes the archive permanently unrecoverable. Do not put the only
copy inside the vault it unlocks.

Plaintext mode is fully supported. It is often appropriate for a trusted,
already-encrypted local disk. For a remote vault it means the storage operator
can read sessions; initialization and `status` say so explicitly.

Encryption mode is recorded in `vault.json` and cannot be switched in place.
Create a new vault to change it.

## Provider overrides

The `[sources]` section can override discovery roots:

```toml
[sources]
agentsight_home = "/home/me/.agentsight"
claude_home = "/home/me/.claude"
codex_home = "/home/me/.codex"
grok_home = "/home/me/.grok"
kimi_home = "/home/me/.kimi-code"
omp_home = "/home/me/.omp/agent"
openclaw_home = "/home/me/.openclaw"
opencode_share = "/home/me/.local/share/opencode"
opencode_state = "/home/me/.local/state/opencode"
extra_dirs = ["/path/to/custom-sessions"]
```

Extra session directories can also be supplied during initialization with
repeatable `--extra-dir DIRECTORY` flags or temporarily via `AKEEP_EXTRA_DIRS`
(colon-separated absolute paths on Unix).

Run `akeep status` after editing. Its JSON form is suitable for monitoring:

```console
akeep status --json
```

## Resource controls

`akeep status` reports available RAM and staging/target disk space before a
commit. It blocks work that cannot preserve a 256 MiB safety reserve or fit the
estimated bounded archive buffers. The default archive pool has four workers;
override it in the configuration only after measuring the machine:

```toml
[archive]
chunk_size = 4194304
compression_level = 3
workers = 2
```

Commit, full `fsck`, and checkout share this worker bound. S3 commits stage at
most 512 MiB of ordinary source files per batch (or one larger file), then use
one recursive AWS CLI upload instead of starting a process per object. The
manifest is still published last, after one final remote inventory and size
check. Existing configurations without `workers` continue to use four.

For temporary or isolated runs, Akeep also honors provider environment
variables. Explicit `[sources]` values take precedence. Claude Code uses
`CLAUDE_CONFIG_DIR`; the older `CLAUDE_HOME` alias remains accepted for Akeep
compatibility. Codex uses `CODEX_HOME`; the other adapters accept `AGENTSIGHT_HOME`,
`GROK_HOME`, `KIMI_CODE_HOME`, `OPENCODE_SHARE_DIR`, and `OPENCODE_STATE_DIR`.

## Everyday version history

Akeep automatically discovers the supported provider files. There is no
required staging step or `add` command:

```console
akeep status
akeep commit -m "before upgrading the agent"
# Work normally, then save another version.
akeep commit -m "after the upgrade"
akeep log
akeep diff HEAD~1 HEAD
```

Commit messages are optional, limited to one short line, and stored inside the
manifest (encrypted together with it in age mode). `HEAD` means the newest
complete commit; `HEAD~N` follows parent links.

## Automatic commits on Linux

```console
akeep schedule install --weekly
akeep schedule status
systemctl --user list-timers 'akeep-*'
journalctl --user -u 'akeep-*.service'
```

The generated timer uses `Persistent=true`, so a missed run starts after the
user manager returns. A six-hour randomized delay prevents synchronized
uploads. The service uses low CPU and idle I/O priority.

Services generated before the Git-like command change invoke `backup`. After
replacing that binary, run `akeep schedule install --weekly` again to atomically
regenerate and reactivate the service with `commit`.

To remove automation without touching data:

```console
akeep schedule uninstall
```

## Recovery drill

Successful upload is not proof of recovery. Regularly run:

```console
akeep log
akeep fsck HEAD
akeep checkout HEAD --to /tmp/akeep-drill
# Smaller provider-native drill when scratch space is limited:
akeep checkout HEAD --provider claude-code --to /tmp/akeep-claude-drill
```

`fsck` performs a full download/decrypt/decompress/hash pass by default.
`fsck --quick` checks manifest structure, object presence, and stored sizes.
Checkout accepts only a new or empty real directory, never follows a target
symlink, writes an incomplete marker until all files pass hashes, and never
modifies live provider directories. A provider-filtered recovery validates all
selected bytes but does not mark the whole commit as fully checked.

## Clone a repository

Copy the active filesystem, S3/R2, or Git repository into a new local bundle:

```console
akeep clone /mnt/backup/akeep-copy
akeep --config /mnt/backup/akeep-copy/config.toml log
akeep --config /mnt/backup/akeep-copy/config.toml fsck HEAD
```

The destination must not exist and must not overlap the source repository or
state directory. Akeep copies every stored object, checks its transport hash,
then walks and checks the cloned commit chain. An interrupted clone keeps
`.akeep-clone-incomplete`. For age encryption, copy the identity separately;
the clone intentionally contains no private key.
