# aws-auth

A CLI for getting AWS credentials out of IAM Identity Center (AWS SSO) and into
whatever needs them — your shell, a single command, `kubectl`, or a script that has
to touch many accounts at once.

It keeps one SSO session in a local cache and exchanges it for short-lived role
credentials on demand, so you sign in through the browser about as often as your
Identity Center session duration requires and not once per command.

## Install

Linux and macOS, into `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.sh | sh
```

Windows, into `%LOCALAPPDATA%\Programs\aws-auth`, which it adds to your user `PATH`:

```powershell
irm https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.ps1 | iex
```

Run the same command again to update; it does nothing if the latest release is already
installed. To pin a release or pick the directory, pass `sh -s -- --version v0.7.0 --dir
/usr/local/bin`, or on Windows `& ([scriptblock]::Create((irm <url>))) -Version v0.7.0
-InstallDir C:\tools`. Each download is checked against the release's `SHA256SUMS`.

Or download a build from the [releases page](../../releases). Artifacts are published for
Linux x64 and arm64 (statically linked against musl), macOS arm64, and Windows x64.

To build from source you need Rust 1.88 or later:

```sh
cargo build --release
# target/release/aws-auth
```

## Getting started

Point it at your Identity Center portal once:

```sh
aws-auth init --sso-start-url https://my-company.awsapps.com/start --sso-region eu-west-2
```

That writes `~/.aws-auth/config.json`. Then use any of the commands below; the first
one opens a browser to authorize the device, and later ones reuse the cached session.

```sh
# run one command with credentials
aws-auth exec -a 111111111111 -r AdminRole -- aws s3 ls

# load credentials into the current shell
eval "$(aws-auth eval -a 111111111111 -r AdminRole)"

# save some typing
aws-auth alias set prod -a 111111111111 -r AdminRole
aws-auth exec -A prod -- aws s3 ls
aws-auth exec -A "$(aws-auth alias list -s)" -- aws s3 ls   # pick one interactively
```

## Commands

| Command | What it does |
| --- | --- |
| `init` | Write or update `config.json` |
| `eval` | Print `export AWS_…` lines (or JSON) for shell evaluation |
| `exec` | Run a command with credentials in its environment |
| `eks` | `token` / `kubeconfig` / `exec` / `context` for EKS clusters |
| `alias` | `set` / `unset` / `list` short names for an account and role |
| `sso` | `list-accounts` / `list-account-roles` available to you |
| `batch exec` | Run a command across many accounts, optionally in parallel |
| `unlock` | Clear the create-token lock (see [Rate limiting](#rate-limiting)) |
| `logout` | End the SSO session and clear the local cache |

Every credential-taking command accepts either `-a <account-id> -r <role>` or
`-A <alias>`, plus:

| Flag | Meaning |
| --- | --- |
| `-C`, `--config-dir` | Config directory. Also read from `AWS_AUTH_CONFIG_DIR`. Defaults to `~/.aws-auth` |
| `-R`, `--region` | AWS region for the credentials. Defaults to `eu-west-2` |
| `-t`, `--refresh-sts-token` | Ignore the cached role credentials and fetch new ones |
| `-i`, `--ignore-cache` | Discard the SSO client registration too, forcing a new device authorization. On `sso` and `batch` listings it also refetches the cached accounts and roles; use `--refresh-list` there to refetch them while keeping the current sign-in |

`--help` on any subcommand lists the rest.

A short flag means the same long flag in every command, so `-o` is always `--output` and
never `--output-dir`. Where two names want the same letter the second takes the uppercase
form — `-a`/`-A` account/alias, `-r`/`-R` role/region, `-c`/`-C` cluster/config-dir,
`-o`/`-O` output/omit-fields, `-f`/`-F` filter/fail-fast, `-d`/`-D` debug/output-dir,
`-p`/`-P` parallel/allow-partial. `-x` is `--context`, as both cases of `c` are taken. The
list forms `batch` takes share the letter of their singular, so `-a` is `--account-ids`
there. `init` configures a machine once and is long-only apart from `-C`.

### eval

```sh
eval "$(aws-auth eval -A prod)"          # export AWS_… (PowerShell $env:… on Windows)
aws-auth eval -A prod --output json      # credential_process JSON
```

Sets `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `AWS_REGION`,
`AWS_DEFAULT_REGION` and `AWS_AUTH_SESSION_EXPIRATION`.

The syntax follows the platform: `sh` (`export`) on macOS and Linux, `powershell` (`$env:`) on
Windows. `--shell` picks the other one, such as `--shell sh` for Git Bash on Windows or
`--shell powershell` for pwsh on Linux. fish reads the `sh` syntax.

`--output json` prints the
[`credential_process`](https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-sourcing-external.html)
format (`Version`, `AccessKeyId`, `SecretAccessKey`, `SessionToken`, `Expiration`,
`AccountId`) plus `Region`, which SDKs ignore. So any AWS SDK or the AWS CLI can get
credentials from aws-auth directly:

```ini
# ~/.aws/config
[profile prod]
credential_process = aws-auth eval -A prod --output json
region = eu-west-2
```

The SDK runs the command without a terminal, so sign in to SSO from a shell first if the
session has expired.

### exec

```sh
aws-auth exec -A prod -- terraform apply
```

The child inherits stdin, stdout and stderr, and **aws-auth exits with the child's
exit status** — so `&&`, `set -e` and CI steps behave as you'd expect. A child killed
by a signal is reported as `128 + signal`, the same as a shell does.

### eks

`token`, `kubeconfig` and `exec` pick a cluster either with `-a <account-id> -r <role>`
or `-A <alias>` plus `-c <cluster>` (and `-R <region>`), or with a saved context, `-x <name>`.

```sh
# save a context: looks the cluster up once and keeps its endpoint and CA
aws-auth eks context set np -A np-admin -c np-london -R eu-west-2 -n apps
aws-auth eks context list                 # -s to pick one and print its name, -s --path its kubeconfig
aws-auth eks context path np              # the context's kubeconfig, -n for another namespace
aws-auth eks context refresh              # fetch endpoints and CAs again (all, or by name)
aws-auth eks context unset np             # also removes its kubeconfigs

export KUBECONFIG="$(aws-auth eks context path np)"
export KUBECONFIG="$(aws-auth eks context list -s --path)"   # pick one interactively
aws-auth eks kubeconfig -x np > np.json   # print a kubeconfig, -n to override the namespace
aws-auth eks exec -x np -- kubectl get pods
aws-auth eks kubeconfig -A np-admin -c np-london   # no context: describes the cluster now
```

`eks token` prints a `client.authentication.k8s.io/v1beta1` `ExecCredential`, so it
can be used directly as a kubeconfig credential plugin. Before 0.7, `aws-auth eks` printed it
without a subcommand; that form is gone, so kubeconfigs calling `aws-auth eks -A …` need
`token` added to their args:

```yaml
users:
  - name: my-cluster
    user:
      exec:
        apiVersion: client.authentication.k8s.io/v1beta1
        command: aws-auth
        args: ["eks", "token", "-A", "prod", "-c", "my-cluster", "-R", "eu-west-2"]
```

`eks kubeconfig` writes exactly that, with the account, role, region and cluster spelled
out, so the file holds no secret and keeps working after its context is unset. It is JSON,
which kubectl reads like YAML. Without `-x` it calls `DescribeCluster` with the role, which
needs `eks:DescribeCluster`.

Each context keeps its kubeconfig under `<config-dir>/eks/contexts/<name>/`: `kubeconfig.json`
with the saved namespace, and `kubeconfig-<namespace>.json` for any other namespace asked for.
`context set` and `refresh` rewrite them, `context unset` deletes them. They are read-only,
because every shell on the context shares them, so `kubectl config set-context` fails rather
than changing another shell's target; pass `-n` to `context path` instead. For the same reason they sign in through the config directory the context lives in
and the `--sso-cache-dir` given to `context set`; change it with `context set -w`. They run
the `aws-auth` binary that set the context, or last refreshed it, by its absolute path.
Context names may use lowercase letters, digits, `.`, `_` and `-`, and not start with `.`; a
name typed in capitals is folded to lowercase.

`eks exec` signs in first, so any device authorization happens before the command starts,
then runs it with `KUBECONFIG` set to the context's kubeconfig. Without a context it writes a
kubeconfig for the run under `<config-dir>/eks/exec` and removes it when the command exits; one
left behind by a killed run is removed by a later `exec` after seven days.
It exits with the command's status, like `exec`.

Tokens are cached per account, role, region and cluster under `<config-dir>/eks/tokens`
(`--eks-cache-dir` to change it), and entries left untouched for seven days are cleaned up.
Before 0.7 they sat directly in `eks/`; those are no longer read, so remove them with
`rm <config-dir>/eks/eks-*`. `--eks-expiry` tunes the
token lifetime, such as `5m` or `10m` (1s to 15m, the longest EKS accepts; default 14m20s).

### Shell integration

[`scripts/`](scripts/) has the same helpers for zsh, bash, fish and PowerShell. They switch a
shell between aliases and EKS contexts and show both in the prompt. Each expects `aws-auth` on
`PATH`.

zsh:

```sh
wget -qO ~/.aws-auth.zsh https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.zsh
cat >> ~/.zshrc <<'EOF'
source ~/.aws-auth.zsh
setopt prompt_subst
RPS1='$(awsauth_status)$(kctx_status)'"$RPS1"
EOF
```

bash:

```sh
wget -qO ~/.aws-auth.bash https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.bash
cat >> ~/.bashrc <<'EOF'
source ~/.aws-auth.bash
PS1='$(awsauth_status)$(kctx_status) '"$PS1"
EOF
```

fish loads anything in `conf.d` itself; add `awsauth_status` and `kctx_status` to your
`fish_right_prompt` to show them:

```fish
wget -qO ~/.config/fish/conf.d/aws-auth.fish https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.fish
```

PowerShell; add `$(awsauth_status)$(kctx_status)` to your `prompt` function to show them:

```powershell
$path = Join-Path (Split-Path $PROFILE) 'aws-auth.ps1'
Invoke-WebRequest https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.ps1 -OutFile $path
Add-Content $PROFILE ". '$path'"
```

- `awsauth` picks an alias interactively; `awsauth prod` skips the picker and `awsauth -t prod`
  refreshes the STS credentials. New credentials replace the old ones whole; if fetching them
  fails, the shell keeps what it had. The alias is kept in `AWS_AUTH_ALIAS`.
- `awsauth_clean` removes the credentials and the alias.
- `awsauth_status` shows `(prod 1h42m)`: green with more than an hour left, yellow with more than
  half an hour, red below that, and `expired` after. It counts down to
  `AWS_AUTH_SESSION_EXPIRATION`, when the role credentials expire, and only changes when the
  prompt is drawn.
- `kctx` picks a context interactively; `kctx np` or `kctx np kube-system` skip the picker.
  It points `KUBECONFIG` at `aws-auth eks context path`. A namespace given is taken as is;
  without one, `kubectl config view` reads the context's saved namespace, or it is `default`. Redefining or refreshing the context
  updates the file, so every shell on it follows.
- `kctx_clean` leaves the context.
- `kctx_status` only reads environment variables, so the prompt never calls kubectl.

Each script asks `eval` for its own syntax with `--shell`, so it works with the binary of any
platform, including bash in Git Bash on Windows. Colours outside zsh are plain ANSI escapes, which older Windows consoles may not render.

### batch exec

```sh
# every account you can see, trying each role in order until one works
aws-auth batch exec -r AdminRole,ReadOnly -p 8 -- aws sts get-caller-identity

# a subset, by id, alias, or account-name regex
aws-auth batch exec -a 111111111111,222222222222 -r AdminRole -- aws s3 ls
aws-auth batch exec -A prod,staging -- aws s3 ls
aws-auth batch exec -f '^prod-' -r AdminRole -- aws s3 ls

# stop dispatching accounts once one of them fails
aws-auth batch exec -F -A prod,staging -- ./migrate.sh
```

Each child additionally gets `AWS_ACCOUNT_ID`. Accounts that resolve under no role are
reported on stderr, and the command fails if none resolved at all. `-d` adds progress
logging.

`-m`, `--output-mode` sets what reaches the terminal. Children's stdout stays on stdout and
their stderr on stderr, and outside `raw` they get no stdin:

| Mode | Shows |
| --- | --- |
| `group` (default) | Each account's output in one block once it finishes, under a `==> <account> (<role>) ok` header on stderr, so accounts never interleave |
| `tag` | Every line as it arrives, prefixed with `[<account>]` |
| `json` | One JSON object per line on stdout for each account once it finishes, with its role, result and output |
| `raw` | Children share the terminal and its stdin, unprefixed; best with `-p 1` for interactive commands |
| `none` | Nothing but aws-auth's own warnings |

`-D <dir>` also saves each account's output to `<account>-stdout.log` /
`<account>-stderr.log`, with any mode but `raw`, and adds a line per account to
`<dir>/results.jsonl`: `status` is `ok`, `failed`, `skipped` or `unresolved`, with `role`,
`exitCode` or `error`, and the log file names where they apply.

```sh
aws-auth batch exec -m tag -r ReadOnly -- aws s3 ls | grep my-bucket
aws-auth batch exec -m json -r ReadOnly -- aws sts get-caller-identity \
  | jq -r 'select(.end.status=="ok") | .stdout | fromjson | .Arn'
aws-auth batch exec -m none -D out -F -A prod,staging -- ./migrate.sh
```

**Any account whose command fails makes aws-auth exit non-zero**, and each failure is
named on stderr — unlike `exec`, the exit status is a pass/fail for the run rather than
a child's own code, since there are many children. Two flags adjust that, and they are
mutually exclusive:

| Flag | Meaning |
| --- | --- |
| `-F`, `--fail-fast` | Stop dispatching accounts that have not started yet, reporting them as skipped. Accounts already in flight are allowed to finish. Changes what runs, not what the run exits with |
| `-P`, `--allow-partial` | Exit 0 as long as one account succeeded. Only a run in which every account failed is a failure |

Without `--allow-partial` the status does not depend on how many accounts you targeted,
so the same broken command cannot pass simply by being pointed at more of them.

### Output formats

`alias list`, `sso list-accounts` and `sso list-account-roles` take `-o json|text`,
`-H` to drop headers, and `-O` to omit columns. Column names are matched ignoring case
and spaces, so `-O accountId`, `-O "Account Id"` and `-O accountid` are equivalent, and
an unrecognised name is an error rather than being ignored.

## Configuration

`config.json` in the config directory:

```json
{
  "startURL": "https://my-company.awsapps.com/start",
  "ssoRegion": "eu-west-2",
  "retryInterval": { "secs": 5, "nanos": 0 },
  "createTokenRetryThreshold": 5,
  "createTokenLockDecay": "PT2H",
  "accountCacheTtl": "PT24H",
  "noBrowser": false,
  "cacheBackend": "file"
}
```

Only `startURL` and `ssoRegion` are required, and they must be non-empty.
`createTokenLockDecay` is an ISO 8601 duration such as `"PT2H"` (a friendly `"2h"` is
accepted too) and may not be negative — use `"PT0S"` to keep a lock until `aws-auth
unlock` clears it. `accountCacheTtl` is how long listed accounts and roles are reused
without asking AWS, in the same format; `"PT0S"` disables that cache. A config still holding the older `[secs, nanos]` form is rewritten in
the current one the next time it is loaded. An invalid value is rejected on load rather than silently ignored. Set
any of them with `aws-auth init --update`, whose duration flags take values such as `30s`,
`5m`, `3h` or `1d` (a plain number is seconds), for example:

```sh
aws-auth init --update --retry-interval 10s --create-token-lock-decay 3h --no-browser true
aws-auth init --update --cache-backend keyring
```

Alongside it live `aliases.json` (your aliases), `eks-contexts.json` (your EKS contexts), `cache.json` (the SSO session and
cached role credentials, or `cache.sealed` with the keyring backend),
`sso-directory.json` (listed accounts and roles, cleared by `aws-auth logout`),
`aws-sso-create-token-lock.json`, and `eks/` (`tokens/` for the token cache, `contexts/` for context kubeconfigs, `exec/` for
the kubeconfig of a running `eks exec`).

## Keyring-protected cache

A new config from `aws-auth init` uses the keyring backend, which encrypts the SSO cache with a key held in the OS
keyring — Keychain on macOS, Credential Manager on Windows, Secret Service on Linux. The
cache is then written to `cache.sealed` and is unreadable without that key, so a copied
or backed-up config directory leaks nothing. On macOS only the aws-auth binary that created
the key can read it silently; a rebuilt or upgraded binary asks once. On Windows and Linux
any process running as you can read it.

If the keyring cannot be reached — over SSH on macOS, or on Linux without a desktop
session — `init` fails and other commands fail before signing in; pass
`--cache-backend file` on such machines. A config without `cacheBackend`, such as one
written before the keyring backend existed, uses the file. Move one over with
`aws-auth init --update --cache-backend keyring`; switching backends means one fresh
sign-in, and a `cache.json` left from the file backend can be deleted.

## Headless hosts

Device authorization prints the user code and verification URL before trying to open a
browser, and carries on if no browser can be opened — so on a machine without one you
can authorize from elsewhere. In that case it polls for as long as the verification
code is valid rather than the shorter interactive window. Set `"noBrowser": true` (or
`aws-auth init --update --no-browser true`) to skip the attempt entirely.

## Rate limiting

Repeatedly failing device authorizations can get your IP blocked by AWS, so aws-auth
counts consecutive failures and refuses to try again once
`createTokenRetryThreshold` is reached. The lock clears itself after
`createTokenLockDecay`, or immediately with:

```sh
aws-auth unlock
```

Set `createTokenRetryThreshold` to `0` to disable locking, or `createTokenLockDecay`
to `0` to make locks permanent until unlocked by hand.

## Notes on behaviour

- **stdout carries only the payload.** Credentials, JSON and tables go to stdout;
  status messages, warnings and errors go to stderr. Capturing stdout is always safe.
- **Exit codes.** `0` on success, `1` on failure, `2` for a command line error, and the
  child's own status for `exec`.
- **File permissions.** On Unix the config directory and `eks/` are created `0700`, and
  `cache.json`, `cache.sealed` and cached EKS tokens are written `0600` — they hold live
  credentials.
  Windows has no equivalent handling and inherits the directory's ACL.
- **Cache writes are atomic**, so a concurrent reader never sees a half-written file.

## Development

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests are unit tests inside each module and need no network or AWS account.

## Licence

[MIT](LICENSE)
