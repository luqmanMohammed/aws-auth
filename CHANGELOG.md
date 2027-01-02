# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.10.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.9.0...v0.10.0) - 2027-01-02

### Added

- make region optional for eval, exec, batch and alias set ([#70](https://github.com/luqmanMohammed/aws-auth/pull/70))
- [**breaking**] require a region from --region or the alias; aliases saved without one and batch now need -R
- *(alias)* add support to save region part of alias

### Changed

- share one listing renderer across alias, sso and eks context
- remove unneeded clones
- own AssumeIdentifier and ResolveError, pass common::Region instead of the SDK type
- refactor (alias): move alias_provider under command/alias

### Dependencies

- *(deps)* bump the actions group with 2 updates
- *(deps)* bump the cargo group with 3 updates
- *(deps)* bump the aws-sdk group with 5 updates

### Fixed

- *(logout)* accept --sso-cache-dir like the other commands
- *(batch)* run accounts in the order given

## [0.9.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.8.0...v0.9.0) - 2026-12-22

### Added

- run batch exec across multiple regions with --regions

### Changed

- parse assume and cluster targets into enums and move the assume resolver to commands
- parse account ids, regions, roles, aliases, cluster names and start URLs into checked types

### Dependencies

- *(deps)* bump softprops/action-gh-release

### Documentation

- document batch regions, per-region output names and checked values in the README

## [0.8.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.7.0...v0.8.0) - 2026-12-20

### Added

- add install and update scripts with SHA256SUMS on releases
- [**breaking**] use camelCase keys in batch exec json output
- add awsauth and kctx shell helpers for zsh, bash, fish and powershell
- [**breaking**] print eval json in the credential_process format
- add eval --shell to choose sh or powershell syntax
- [**breaking**] rename AWS_SSO_SESSION_EXPIRATION to AWS_AUTH_SESSION_EXPIRATION
- validate region flags
- add alias list --select to pick an alias interactively
- keep aliases sorted by name

### Changed

- share the fuzzy picker between commands

### Documentation

- rework README around init flags, split eks by subcommand, fix stale examples

## [0.7.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.6.2...v0.7.0) - 2026-12-18

### Added

- add zsh kctx helpers for switching EKS contexts
- [**breaking**] replace eks with token, kubeconfig, exec and context subcommands; kubeconfigs calling `aws-auth eks -A …` need `token` added to their args

### Changed

- move the EKS token cache to `eks/tokens`; tokens cached directly in `eks/` are no longer read, so remove them with `rm <config-dir>/eks/eks-*`

- compose command flags from shared argument groups
- move child process spawning to utils::process
- move the AWS API clients under src/aws with one shared runtime

### Fixed

- allow clearing the read-only flag of context kubeconfigs on windows

## [0.6.2](https://github.com/luqmanMohammed/aws-auth/compare/v0.6.1...v0.6.2) - 2026-12-12

### Dependencies

- *(deps)* bump the cargo group across 1 directory with 5 updates

### Fixed

- upgrade deps, drop legacy rustls stack and port to jiff 1.x

## [0.6.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.5.0...v0.6.0) - 2026-10-09

### Added

- add init --cache-backend, defaulting new configs to the keyring and failing init when it is unreachable
- add batch exec --output-mode with group, tag, json, raw and none, and record per-account results in results.jsonl

### Dependencies

- *(deps)* bump aws-smithy-runtime-api

### Fixed

- drop the unused mut in owner_only on windows
- make the grouped output temp file owner-only on linux

## [0.5.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.4.0...v0.5.0) - 2026-09-27

### Added

- add a keyring cache backend that seals the SSO cache with a key held in the OS keyring
- cache listed SSO accounts and roles with an accountCacheTtl config and a --refresh-list flag
- accept human-friendly durations such as 3h or 30m on the CLI duration flags

### Changed

- replace the lock provider trait with a typestate Lockout built on Expiring
- store retryInterval as a jiff duration and migrate its legacy format on load
- replace chrono with jiff and migrate legacy lock decay configs on load
- move the AWS SDK behind a blocking AwsApi trait and drop async everywhere else

### Fixed

- cap --eks-expiry at 15m, the longest token EKS accepts
- let logout recover from an unreadable SSO cache and clear the listing cache on a new sign-in
- clear the create-token lock count on a completed authorization
- poll device authorization until the device code expires

## [0.4.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.3.1...v0.4.0) - 2026-08-27

### Added

- add --allow-partial to batch exec
- add fail-fast to batch

### Changed

- give every short flag one meaning across the CLI
- verify sso config before use and drop chrono from retry delays

### Fixed

- reject a negative create-token lock decay
- poll through transport failures during device authorization
- exit non-zero whenever a batch account fails
- report locking as disabled only when the threshold is zero
- allow --no-browser without an explicit true/false value
- write config.json and aliases.json owner-only and atomically
- only retry recoverable create-token polling errors
- recover from an unreadable create-token lock

## [0.3.1](https://github.com/luqmanMohammed/aws-auth/compare/v0.3.0...v0.3.1) - 2026-08-22

### Documentation

- generate the changelog with release-plz

## [0.3.0](https://github.com/luqmanMohammed/aws-auth/compare/v0.2.9...v0.3.0) - 2026-08-22

### Security

- Credential caches are written owner-only (`0600`), and directories aws-auth creates
  are `0700`. Files left behind by earlier versions are tightened on the next write.
  Unix only; Windows inherits the directory's ACL.
- Cache writes are atomic, so a concurrent reader can no longer see a half-written
  `cache.json`. A path that is a symlink is written through rather than replaced.
- An unlocatable home directory is an error instead of silently falling back to a
  world-writable temp directory.
- CI grants `contents: read` to the build matrix; only the release job can write.

### Added

- `noBrowser` config setting, for hosts that have no browser to open.
- Expired EKS tokens are pruned once they have been untouched for seven days.
- `--omit-fields` rejects names that match no column instead of ignoring them.

### Fixed

- `init --update` and `init --recreate` did nothing at all; the condition made both
  flags unreachable.
- `init` validates its inputs before touching the config directory. `--recreate`
  without a start URL and region used to delete the directory and only then fail.
- `init` honours `AWS_AUTH_CONFIG_DIR`, which every other command already did.
- `exec` exits with the child's status, so `&&`, `set -e` and CI steps see failures.
  A signalled child reports `128 + signal`.
- A missing or malformed config is reported instead of panicking, so the message
  explaining how to run `init` is actually shown.
- An SSO scope is requested at registration, which is what makes Identity Center
  issue a refresh token. Access tokens are now renewed silently rather than needing a
  browser at every expiry, and clients registered by older versions re-register
  themselves on the next device authorization.
- An expired access token no longer discards the refresh token alongside it.
- A rejected access token is re-acquired once per run before failing.
- A freshly obtained SSO token is kept even when the credential fetch that triggered
  it fails, instead of forcing another browser sign-in.
- Device authorization prints the verification URL and continues when no browser can
  be opened, and then polls for as long as the code is valid.
- `batch exec` fails when no credentials resolved, and reports skipped accounts
  without needing `--debug`.
- `batch --role-order` splits on commas, like `--account-ids` and `--aliases`.
- `batch --parallel 0` is rejected rather than panicking.
- `--omit-fields` matches column names in either output format, ignoring case and
  spacing.
- `sso list-accounts` and `sso list-account-roles` tolerate accounts with fields the
  API left unset.
- A zero `createTokenRetryThreshold` disables locking, as documented.
- Lock provider errors are reported instead of hitting a `todo!()`.
- Remaining panics on unexpected values removed, including the credential expiry
  conversion, duration conversions, and short rows in text output.
- `--eks-expiry-seconds` is bounded to the range AWS accepts.
- `AWS_SESSION_TOKEN` is left unset rather than exported empty when there is no token.

### Changed

- Errors print as plain text on stderr with a proper exit code, rather than a
  quoted `Debug` string. `1` for failures, `2` for command line errors.
- Status messages go to stderr, leaving stdout for payload only.
- `init` no longer advertises short flags that mean something else in other
  subcommands; the old letters still work. `-C` is now the documented config-dir flag.
- Runs on a single-threaded async runtime, since parallelism comes from the worker
  pool rather than tokio tasks. Polling sleeps no longer block the runtime.
- Release builds use link time optimisation and are stripped, roughly halving the
  binary.
- `tokio` is declared with only the features this crate uses.

### Internal

- Minimum supported Rust version declared as 1.88.
- Test suite added, covering file permissions, locking, cache resolution, the `init`
  flag matrix, EKS token caching and pruning, exit codes and output formatting. The
  tests were written by AI and are marked as unreviewed.
- CI lints with `clippy --all-targets -- -D warnings` and runs tests before the
  release build.
