# aws-auth

A CLI for getting AWS credentials out of IAM Identity Center (AWS SSO) and into
whatever needs them — your shell, a single command, `kubectl`, or a script that has
to touch many accounts at once.

It keeps one SSO session in a local cache and exchanges it for short-lived role
credentials on demand, so you sign in through the browser about as often as your
Identity Center session duration requires and not once per command.

- [aws-auth](#aws-auth)
  - [Install](#install)
  - [Getting started](#getting-started)
  - [Commands](#commands)
    - [eval](#eval)
    - [exec](#exec)
    - [eks](#eks)
      - [eks context](#eks-context)
      - [eks exec](#eks-exec)
      - [eks kubeconfig](#eks-kubeconfig)
      - [eks token](#eks-token)
    - [batch exec](#batch-exec)
    - [Output formats](#output-formats)
  - [Shell integration](#shell-integration)
  - [Configuration](#configuration)
  - [Keyring-protected cache](#keyring-protected-cache)
  - [Headless hosts](#headless-hosts)
  - [Rate limiting](#rate-limiting)
  - [Notes on behaviour](#notes-on-behaviour)
  - [Development](#development)
  - [Licence](#licence)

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
installed. Each download is checked against the release's `SHA256SUMS`. To pin a release or
pick the directory:

```sh
curl -fsSL https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.sh \
  | sh -s -- --version v0.7.0 --dir /usr/local/bin
```

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.ps1))) -Version v0.7.0 -InstallDir C:\tools
```

Or download a build from the [releases page](../../releases). Artifacts are published for
Linux x64 and arm64 (statically linked against musl), macOS arm64, and Windows x64.

To build from source you need Rust 1.94.1 or later:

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
aws-auth alias set prod-eu -a 111111111111 -r AdminRole -R eu-west-2   # with its own region
aws-auth exec -A prod-eu -R us-east-1 -- aws s3 ls   # in another region
aws-auth exec -A "$(aws-auth alias list -s)" -- aws s3 ls   # pick one interactively
```

## Commands

| Command | What it does |
| --- | --- |
| `init` | Write or update `config.json` |
| `eval` | Print `export AWS_…` lines (or JSON) for shell evaluation |
| `exec` | Run a command with credentials in its environment |
| `eks` | `token` / `kubeconfig` / `exec` / `context` for EKS clusters |
| `alias` | `set` / `unset` / `list` short names for an account and role, and optionally a region |
| `sso` | `list-accounts` / `list-account-roles` available to you |
| `batch exec` | Run a command across many accounts, optionally in parallel |
| `unlock` | Clear the create-token lock (see [Rate limiting](#rate-limiting)) |
| `logout` | End the SSO session and clear the local cache |

Every credential-taking command accepts either `-a <account-id> -r <role>` or
`-A <alias>`, plus:

| Flag | Meaning |
| --- | --- |
| `-C`, `--config-dir` | Config directory. Also read from `AWS_AUTH_CONFIG_DIR`. Defaults to `~/.aws-auth` |
| `--sso-cache-dir` | Where the SSO session is cached. Defaults to the config directory |
| `-R`, `--region` | AWS region, exported as `AWS_REGION` and `AWS_DEFAULT_REGION`. Defaults to the alias's region, except in `batch`. Optional for `eval`, `exec` and `batch`, which set no region without one, leaving the one your shell or AWS config chooses. `eks` requires one to find the cluster. `batch` takes a list, as `--regions`, and runs every account in each |
| `-t`, `--refresh-sts-token` | Ignore the cached role credentials and fetch new ones |
| `-i`, `--ignore-cache` | Ignore every cache, including the SSO client registration, forcing a new device authorization |

`sso` listings and `batch` take `--refresh-list` to refetch the cached account list while
keeping the current sign-in; `-i` refetches it too. `--help` on any subcommand lists the rest,
and a short flag means the same long flag in every command, or its list form in `batch`.

Account IDs (12 digits), regions (such as `eu-west-2` or `us-gov-west-1`) and EKS cluster
names are checked as they are parsed, so a typo fails before anything signs in.

There is no default region: aws-auth never picks one nobody chose.

### eval

```sh
eval "$(aws-auth eval -A prod)"          # export AWS_… (PowerShell $env:… on Windows)
aws-auth eval -A prod --output json      # credential_process JSON
```

Sets `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN` and
`AWS_AUTH_SESSION_EXPIRATION`, plus `AWS_REGION` and `AWS_DEFAULT_REGION` when a region is
given or the alias has one.

The syntax follows the platform: `sh` (`export`) on macOS and Linux, `powershell` (`$env:`) on
Windows. `--shell` picks the other one, such as `--shell sh` for Git Bash on Windows or
`--shell powershell` for pwsh on Linux. fish reads the `sh` syntax.

`--output json` prints the
[`credential_process`](https://docs.aws.amazon.com/cli/latest/userguide/cli-configure-sourcing-external.html)
format (`Version`, `AccessKeyId`, `SecretAccessKey`, `SessionToken`, `Expiration`,
`AccountId`) plus `Region` when there is one, which SDKs ignore. So any AWS SDK or the AWS CLI can get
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
or `-A <alias>` plus `-c <cluster>` (and `-R <region>`, unless the alias has the right one), or with a saved context, `-x <name>`.
Upgrading from before 0.7? See the [changelog](CHANGELOG.md#070---2026-12-18).

#### eks context

A context looks the cluster up once and keeps its endpoint and CA.

```sh
aws-auth eks context set np -A np-admin -c np-london -R eu-west-2 -n apps
aws-auth eks context list                 # -s to pick one and print its name, -s --path its kubeconfig
aws-auth eks context path np              # the context's kubeconfig, -n for another namespace
aws-auth eks context refresh              # fetch endpoints and CAs again (all, or by name)
aws-auth eks context unset np             # also removes its kubeconfigs

export KUBECONFIG="$(aws-auth eks context path np)"
export KUBECONFIG="$(aws-auth eks context list -s --path)"   # pick one interactively
```

Each context keeps its kubeconfigs under `<config-dir>/eks/contexts/<name>/`:

- `kubeconfig.json` uses the saved namespace, and `kubeconfig-<namespace>.json` is written for
  any other namespace asked for with `-n`.
- `context set` and `context refresh` rewrite them, and `context unset` deletes them.
- They are read-only, because every shell on the context shares them: `kubectl config
  set-context` fails rather than changing another shell's target. Use `context path -n`
  for another namespace instead.
- They sign in through the config directory the context lives in and the `--sso-cache-dir`
  given to `context set`. To change it, run `context set -w` (overwrite) again with the new
  directory.
- They run the `aws-auth` binary that set the context, or last refreshed it, by its absolute
  path.

Context names may use lowercase letters, digits, `.`, `_` and `-`, and not start with `.`; a
name typed in capitals is folded to lowercase.

#### eks exec

```sh
aws-auth eks exec -x np -- kubectl get pods
```

It signs in first, so any device authorization happens before the command starts, then runs
the command with `KUBECONFIG` set to the context's kubeconfig. Without a context it writes a
kubeconfig for the run under `<config-dir>/eks/exec` and removes it when the command exits; one
left behind by a killed run is removed by a later `exec` after seven days. It exits with the
command's status, like `exec`.

#### eks kubeconfig

```sh
aws-auth eks kubeconfig -x np > np.json             # -n to override the namespace
aws-auth eks kubeconfig -A np-admin -c np-london    # no context: describes the cluster now
```

It prints a kubeconfig whose user runs [`eks token`](#eks-token), with the account, role,
region and cluster spelled out, so the file holds no secret and keeps working after its
context is unset. It is JSON, which kubectl reads like YAML. Without `-x` it calls
`DescribeCluster` with the role, which needs `eks:DescribeCluster`.

#### eks token

It prints a `client.authentication.k8s.io/v1beta1` `ExecCredential`, so it can be used
directly as a kubeconfig credential plugin:

```yaml
users:
  - name: my-cluster
    user:
      exec:
        apiVersion: client.authentication.k8s.io/v1beta1
        command: aws-auth
        args: ["eks", "token", "-A", "prod", "-c", "my-cluster", "-R", "eu-west-2"]
```

Tokens are cached per account, role, region and cluster under `<config-dir>/eks/tokens`
(`--eks-cache-dir` to change it), and entries left untouched for seven days are cleaned up.
`--eks-expiry` tunes the token lifetime, such as `5m` or `10m` (1s to 15m, the longest EKS
accepts; default 14m20s).

### batch exec

```sh
# every account you can see, trying each role in order until one works
aws-auth batch exec -r AdminRole,ReadOnly -p 8 -- aws sts get-caller-identity

# a subset, by id, alias, or account-name regex
aws-auth batch exec -a 111111111111,222222222222 -r AdminRole -- aws s3 ls
aws-auth batch exec -A prod,staging -r AdminRole -- aws s3 ls   # only the aliases' accounts
aws-auth batch exec -f '^prod-' -r AdminRole -- aws s3 ls

# every account in each of several regions
aws-auth batch exec -A prod,staging -r AdminRole -R eu-west-2,us-east-1 -- aws ec2 describe-vpcs

# stop dispatching accounts once one of them fails
aws-auth batch exec -F -A prod,staging -r AdminRole -- ./migrate.sh
```

`-a`, `-r`, `-A` and `-R` each take one comma-separated list, given once; a repeated entry
is dropped, keeping the first. `-r` is required, whichever way the accounts are chosen: `-A`
uses only each alias's account, never its saved role or region. With `-R` every account runs
once per region given, and each run is named `<account>-<region>` in the output below. Without
it each account runs once with no region set, named `<account>`, and `region` is left out of
the JSON below.

Each child additionally gets `AWS_ACCOUNT_ID`, plus `AWS_REGION` and `AWS_DEFAULT_REGION` when
it runs in a region. Accounts that resolve under no
role are reported on stderr, and the command fails if none resolved at all. `-d` adds progress
logging.

`-m`, `--output-mode` sets what reaches the terminal. Children's stdout stays on stdout and
their stderr on stderr, except in `json` mode, where both go into the line on stdout. Outside
`raw` they get no stdin:

| Mode | Shows |
| --- | --- |
| `group` (default) | Each account's output in one block once it finishes, under a `==> <account>-<region> (<role>) ok` header on stderr, so accounts never interleave |
| `tag` | Every line as it arrives, prefixed with `[<account>-<region>]` |
| `json` | One JSON object per line on stdout for each account once it finishes, with its role, result and output |
| `raw` | Children share the terminal and its stdin, unprefixed; best with `-p 1` for interactive commands |
| `none` | Nothing but aws-auth's own warnings |

A `json` line looks like this:

```json
{"name":"111111111111-eu-west-2","start":{"accountId":"111111111111","region":"eu-west-2","role":"AdminRole"},"end":{"status":"ok","exitCode":0},"stdout":"…","stderr":""}
```

`-D <dir>` also saves each account's output to `<account>-<region>-stdout.log` /
`<account>-<region>-stderr.log`, with any mode but `raw`, and adds a line per account and
region to `<dir>/results.jsonl`:

```json
{"accountId":"111111111111","region":"eu-west-2","role":"AdminRole","status":"failed","exitCode":3,"stdout":"111111111111-eu-west-2-stdout.log","stderr":"111111111111-eu-west-2-stderr.log"}
```

`status` is `ok`, `failed`, `skipped` or `unresolved`. `role`, `exitCode`, `error` and the log
file names appear where they apply. A `json` line's `end` takes the same `status`, `exitCode`
and `error`.

```sh
aws-auth batch exec -m tag -r ReadOnly -R eu-west-2 -- aws s3 ls | grep my-bucket
aws-auth batch exec -m json -r ReadOnly -R eu-west-2 -- aws sts get-caller-identity \
  | jq -r 'select(.end.status=="ok") | .stdout | fromjson | .Arn'
aws-auth batch exec -m none -D out -F -A prod,staging -r AdminRole -R eu-west-2 -- ./migrate.sh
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

`alias list`, `eks context list`, `sso list-accounts` and `sso list-account-roles` take
`-o json|text`, `-H` to drop headers, and `-O` to omit columns. Column names are matched
ignoring case and spaces, so `-O accountId`, `-O "Account Id"` and `-O accountid` are
equivalent, and an unrecognised name is an error rather than being ignored.

## Shell integration

[`scripts/`](scripts/) has the same helpers for zsh, bash, fish and PowerShell. They switch a
shell between aliases and EKS contexts and show both in the prompt. Each expects `aws-auth` on
`PATH`.

zsh:

```sh
curl -fsSLo ~/.aws-auth.zsh https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.zsh
cat >> ~/.zshrc <<'EOF'
source ~/.aws-auth.zsh
setopt prompt_subst
RPS1='$(awsauth_status)$(kctx_status)'"$RPS1"
EOF
```

bash:

```sh
curl -fsSLo ~/.aws-auth.bash https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.bash
cat >> ~/.bashrc <<'EOF'
source ~/.aws-auth.bash
PS1='$(awsauth_status)$(kctx_status) '"$PS1"
EOF
```

fish loads anything in `conf.d` itself; add `awsauth_status` and `kctx_status` to your
`fish_right_prompt` to show them:

```fish
curl -fsSL --create-dirs -o ~/.config/fish/conf.d/aws-auth.fish https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/aws-auth.fish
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
  without one, `kubectl config view` reads the context's saved namespace, or it is `default`.
  Redefining or refreshing the context updates the file, so every shell on it follows.
- `kctx_clean` leaves the context.
- `kctx_status` only reads environment variables, so the prompt never calls kubectl.

Each script asks `eval` for its own syntax with `--shell`, so it works with the binary of any
platform, including bash in Git Bash on Windows. Colours outside zsh are plain ANSI escapes,
which older Windows consoles may not render.

## Configuration

`aws-auth init` sets up the config directory, `aws-auth init --update` changes the settings
you pass and keeps the rest, and `aws-auth init --recreate` starts over.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--sso-start-url` | required for a new config | Your Identity Center portal URL, starting `https://` |
| `--sso-region` | required for a new config | The region Identity Center is hosted in |
| `--retry-interval` | `5s` | How long to wait between polls while a device authorization is pending |
| `--create-token-retry-threshold` | `5` | Consecutive failed authorizations before aws-auth locks (see [Rate limiting](#rate-limiting)); `0` disables locking |
| `--create-token-lock-decay` | `2h` | How long a lock lasts; `0` keeps it until `aws-auth unlock` |
| `--account-cache-ttl` | `24h` | How long listed accounts and roles are reused without asking AWS; `0` disables the cache |
| `--no-browser` | off | Never try to open a browser (see [Headless hosts](#headless-hosts)); `--no-browser false` turns it back off |
| `--cache-backend` | `keyring` | `keyring` or `file` (see [Keyring-protected cache](#keyring-protected-cache)) |

Durations take values such as `30s`, `5m`, `3h` or `1d`; a plain number is seconds.

```sh
aws-auth init --update --retry-interval 10s --create-token-lock-decay 3h
aws-auth init --update --no-browser
```

The config directory holds:

| Path | Contents |
| --- | --- |
| `config.json` | These settings |
| `aliases.json` | Your aliases |
| `eks-contexts.json` | Your EKS contexts |
| `cache.json`, or `cache.sealed` with the keyring backend | The SSO session and cached role credentials |
| `sso-directory.json` | Listed accounts and roles, cleared by `aws-auth logout` |
| `aws-sso-create-token-lock.json` | The [rate-limiting](#rate-limiting) lock |
| `eks/` | `tokens/` for the token cache, `contexts/` for context kubeconfigs, `exec/` for the kubeconfig of a running `eks exec` |

Account IDs, regions, cluster names and the start URL in these files are checked when they
are read, the same as on the command line, so a hand-edited file holding a malformed one fails
to load with the reason.

## Keyring-protected cache

A new config from `aws-auth init` uses the keyring backend, which encrypts the SSO cache
with a key held in the OS keyring — Keychain on macOS, Credential Manager on Windows, Secret
Service on Linux. The cache is then written to `cache.sealed` and is unreadable without that
key, so a copied or backed-up config directory leaks nothing. On macOS only the aws-auth
binary that created the key can read it silently; a rebuilt or upgraded binary asks once. On
Windows and Linux any process running as you can read it.

If the keyring cannot be reached — over SSH on macOS, or on Linux without a desktop
session — `init` fails and other commands fail before signing in; pass
`--cache-backend file` on such machines. A config set up before the keyring backend
existed keeps using the file; move it over with
`aws-auth init --update --cache-backend keyring`. Switching backends means one fresh
sign-in, and a `cache.json` left from the file backend can be deleted.

## Headless hosts

Device authorization prints the user code and verification URL before trying to open a
browser, and carries on if no browser can be opened — so on a machine without one you
can authorize from elsewhere. In that case it polls for as long as the verification
code is valid rather than the shorter interactive window. Run
`aws-auth init --update --no-browser` to skip the attempt entirely.

## Rate limiting

Repeatedly failing device authorizations can get your IP blocked by AWS, so aws-auth
counts consecutive failures and refuses to try again once the retry threshold (5 by
default) is reached. The lock clears itself after the lock decay (2 hours by default), or
immediately with:

```sh
aws-auth unlock
```

`aws-auth init --update --create-token-retry-threshold 0` disables locking, and
`--create-token-lock-decay 0` keeps locks until unlocked by hand.

## Notes on behaviour

- **stdout carries only the payload.** Credentials, JSON and tables go to stdout;
  status messages, warnings and errors go to stderr. Capturing stdout is always safe.
- **Exit codes.** `0` on success, `1` on failure, `2` for a command line error, and the
  child's own status for `exec` and `eks exec`.
- **File permissions.** On Unix the config directory and `eks/` are created `0700`, and
  `cache.json`, `cache.sealed` and cached EKS tokens are written `0600` — they hold live
  credentials. Windows has no equivalent handling and inherits the directory's ACL.
- **Cache writes are atomic**, so a concurrent reader never sees a half-written file.

## Development

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests are unit tests inside each module and need no network or AWS account. The shell
helpers have their own tests, which stub `aws-auth`:

```sh
zsh -f scripts/tests/test.zsh
bash --norc scripts/tests/test.bash
fish --no-config scripts/tests/test.fish
pwsh -NoProfile -File scripts/tests/test.ps1
```

## Licence

[MIT](LICENSE)
