use crate::aws_sso::config::CacheBackend;
use crate::commands::eks::{ContextName, Namespace};
use crate::common::{self, AccountId, ClusterName, Region, Role, StartUrl};
use clap::error::ErrorKind;
use clap::{ArgMatches, Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use jiff::SignedDuration;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// AWS-Auth: A CLI tool for AWS authentication and credential management
///
/// Manages AWS credentials, SSO sessions, role assumptions, and provides integrations
/// with services like EKS. Simplifies credential workflows across multiple accounts.
#[derive(Parser)]
#[command(about, version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

// Every short flag in the CLI is declared here and means the same long flag in every command,
// so no argument may carry an inline `short`, a derived `short`, or a `short_alias`. The letter
// is mnemonic for the noun in the long name, and where two nouns want the same letter the
// second takes the uppercase form: account/alias, role/region, cluster/config-dir,
// output/omit-fields, filter/fail-fast, debug/output-dir, parallel/allow-partial. Context takes
// `x`, as cluster and config-dir hold both cases of `c`. `h` and `V` belong to clap. A letter
// covers a concept, so the list forms the batch commands take share the letter of their
// singular (--account-ids with --account, and so on).
//
// `init` sets a machine up once, so its own arguments are long-only; the only short it carries
// is --config-dir, which it shares with everything else.
const ARG_SHORT_ACCOUNT: char = 'a';
const ARG_SHORT_ALIAS: char = 'A';
const ARG_SHORT_ROLE: char = 'r';
const ARG_SHORT_REGION: char = 'R';
const ARG_SHORT_CLUSTER: char = 'c';
const ARG_SHORT_CONFIG_DIR: char = 'C';
const ARG_SHORT_IGNORE_CACHE: char = 'i';
const ARG_SHORT_REFRESH_STS_TOKEN: char = 't';
const ARG_SHORT_OUTPUT: char = 'o';
const ARG_SHORT_OMIT_FIELDS: char = 'O';
const ARG_SHORT_NO_HEADERS: char = 'H';
const ARG_SHORT_ACCOUNT_FILTER_REGEX: char = 'f';
const ARG_SHORT_FAIL_FAST: char = 'F';
const ARG_SHORT_PARALLEL: char = 'p';
const ARG_SHORT_ALLOW_PARTIAL: char = 'P';
const ARG_SHORT_DEBUG: char = 'd';
const ARG_SHORT_OUTPUT_DIR: char = 'D';
const ARG_SHORT_OVERWRITE: char = 'w';
const ARG_SHORT_OUTPUT_MODE: char = 'm';
const ARG_SHORT_CONTEXT: char = 'x';
const ARG_SHORT_NAMESPACE: char = 'n';
const ARG_SHORT_SELECT: char = 's';

/// Defines output format options for command results
#[derive(clap::ValueEnum, Clone, Debug)]
pub enum OutputFormat {
    /// JSON formatted output for programmatic consumption
    Json,
    /// Plain text formatted output for human readability
    Text,
}

impl std::fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutputFormat::Json => write!(f, "json"),
            OutputFormat::Text => write!(f, "text"),
        }
    }
}

/// Defines output format options for eval command results
#[derive(clap::ValueEnum, Clone, Debug)]
pub enum EvalOutputFormat {
    /// JSON in the credential_process format, plus Region when there is one
    Json,
    /// Plain text formatted output for shell readability
    Eval,
}

impl std::fmt::Display for EvalOutputFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EvalOutputFormat::Json => write!(f, "json"),
            EvalOutputFormat::Eval => write!(f, "eval"),
        }
    }
}

/// Shell syntax of the eval output format
#[derive(clap::ValueEnum, Clone, Debug, PartialEq, Eq)]
pub enum EvalShell {
    /// export NAME='value', read by sh, bash, zsh and fish
    Sh,
    /// $env:NAME="value", read by PowerShell
    Powershell,
}

impl EvalShell {
    #[cfg(windows)]
    pub const NATIVE: EvalShell = EvalShell::Powershell;
    #[cfg(not(windows))]
    pub const NATIVE: EvalShell = EvalShell::Sh;
}

/// Each item once, in the order first given, so a batch never targets the same thing twice.
/// Clap only collects repeated values into a `Vec`, so the whole comma-separated list is taken
/// as one value and split here, where the repeats can be seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unique<T>(Vec<T>);

impl<T> std::ops::Deref for Unique<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.0
    }
}

impl<'a, T> IntoIterator for &'a Unique<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T> FromStr for Unique<T>
where
    T: FromStr + PartialEq,
    T::Err: std::fmt::Display,
{
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut items = Vec::new();
        for item in s.split(',') {
            let item = item.parse().map_err(|err| format!("{item:?}: {err}"))?;
            if !items.contains(&item) {
                items.push(item);
            }
        }
        Ok(Self(items))
    }
}

/// A bare number is seconds, which keeps the values the old `--*-seconds` flags took working.
/// A day is taken as 24 hours.
fn parse_duration(s: &str) -> Result<SignedDuration, String> {
    if let Ok(secs) = s.parse::<i64>() {
        return Ok(SignedDuration::from_secs(secs));
    }
    s.parse::<jiff::Span>()
        .and_then(|span| span.to_duration(jiff::SpanRelativeTo::days_are_24_hours()))
        .map_err(|err| {
            format!("expected a duration such as 30s, 5m, 2h or 1d (or plain seconds): {err}")
        })
}

fn parse_eks_expiry(s: &str) -> Result<SignedDuration, String> {
    let expiry = parse_duration(s)?;
    if (SignedDuration::from_secs(1)..=SignedDuration::from_mins(15)).contains(&expiry) {
        Ok(expiry)
    } else {
        Err("must be between 1s and 15m, the longest EKS accepts".to_string())
    }
}

/// Folded to lowercase, so a context typed in any case finds the one saved.
fn parse_context_name(s: &str) -> Result<ContextName, String> {
    s.to_ascii_lowercase().parse()
}

/// Clap derives `Args` only for structs, so an enum of what the flags mean is filled through
/// the struct clap derives for them and converted with `TryFrom`, failing as a usage error.
macro_rules! args_via {
    ($target:ty, $input:ty) => {
        impl FromArgMatches for $target {
            fn from_arg_matches(matches: &ArgMatches) -> Result<Self, clap::Error> {
                <$input>::from_arg_matches(matches)?.try_into()
            }

            fn update_from_arg_matches(&mut self, matches: &ArgMatches) -> Result<(), clap::Error> {
                *self = Self::from_arg_matches(matches)?;
                Ok(())
            }
        }

        impl Args for $target {
            fn group_id() -> Option<clap::Id> {
                <$input>::group_id()
            }

            fn augment_args(command: clap::Command) -> clap::Command {
                <$input>::augment_args(command)
            }

            fn augment_args_for_update(command: clap::Command) -> clap::Command {
                <$input>::augment_args_for_update(command)
            }
        }
    };
}

#[derive(Args)]
#[group(required = true, multiple = true)]
struct AssumeInput {
    /// AWS Account ID to authenticate against (must be 12 digits)
    #[arg(short = ARG_SHORT_ACCOUNT, long, requires="role", conflicts_with="alias")]
    account: Option<AccountId>,

    /// AWS IAM Role to assume during authentication
    #[arg(short = ARG_SHORT_ROLE, long, requires="account", conflicts_with="alias")]
    role: Option<Role>,

    /// Predefined alias for an account and role, and optionally a region
    /// Use instead of specifying account and role separately
    #[arg(short = ARG_SHORT_ALIAS, long, conflicts_with="account", conflicts_with="role")]
    alias: Option<common::Alias>,
}

/// Who to sign in as: an account and role given directly, or an alias naming both and
/// optionally a region.
#[derive(Clone, Debug, PartialEq)]
pub enum AssumeTarget {
    Direct { account: AccountId, role: Role },
    Alias(common::Alias),
}

impl TryFrom<AssumeInput> for AssumeTarget {
    type Error = clap::Error;

    fn try_from(input: AssumeInput) -> Result<Self, Self::Error> {
        match input {
            AssumeInput {
                account: Some(account),
                role: Some(role),
                alias: None,
            } => Ok(Self::Direct { account, role }),
            AssumeInput {
                account: None,
                role: None,
                alias: Some(alias),
            } => Ok(Self::Alias(alias)),
            _ => Err(clap::Error::raw(
                ErrorKind::MissingRequiredArgument,
                "give --account with --role, or --alias\n",
            )),
        }
    }
}

args_via!(AssumeTarget, AssumeInput);

/// Where aws-auth keeps its configuration
#[derive(Args)]
pub struct ConfigDirArgs {
    /// Custom directory for AWS Auth configuration
    /// Can be set via AWS_AUTH_CONFIG_DIR environment variable
    /// Default: ~/.aws-auth
    #[arg(short = ARG_SHORT_CONFIG_DIR, long, env = "AWS_AUTH_CONFIG_DIR")]
    pub config_dir: Option<PathBuf>,
}

impl ConfigDirArgs {
    pub fn config_dir(&self) -> Option<&Path> {
        self.config_dir.as_deref()
    }
}

/// Where aws-auth keeps its configuration and the SSO session
#[derive(Args)]
pub struct SsoDirsArgs {
    #[command(flatten)]
    pub config: ConfigDirArgs,

    /// Custom directory for storing SSO authentication tokens
    /// Default: Value specified for config-dir
    #[arg(long)]
    pub sso_cache_dir: Option<PathBuf>,
}

impl SsoDirsArgs {
    pub fn config_dir(&self) -> Option<&Path> {
        self.config.config_dir()
    }

    pub fn sso_cache_dir(&self) -> Option<&Path> {
        self.sso_cache_dir.as_deref()
    }
}

/// Signing in to AWS SSO
#[derive(Args)]
pub struct SsoSessionArgs {
    #[command(flatten)]
    pub dirs: SsoDirsArgs,

    /// Force new credential retrieval instead of using cached credentials
    /// Discards the SSO client registration too, so this starts a new device
    /// authorization rather than only refetching role credentials
    /// Default: false (use cached credentials when available)
    #[arg(short = ARG_SHORT_IGNORE_CACHE, long, default_value_t = false)]
    pub ignore_cache: bool,
}

/// Signing in to AWS SSO to assume a role
#[derive(Args)]
pub struct RoleSessionArgs {
    #[command(flatten)]
    pub sso: SsoSessionArgs,

    /// Force refresh of the STS token even if current token is valid
    /// Default: false (use existing valid token)
    #[arg(short = ARG_SHORT_REFRESH_STS_TOKEN, long, default_value_t = false)]
    pub refresh_sts_token: bool,
}

/// Signing in to AWS SSO to list accounts and roles
#[derive(Args)]
pub struct ListSessionArgs {
    #[command(flatten)]
    pub sso: SsoSessionArgs,

    /// Refetch the listed accounts and roles instead of using the cached copy
    /// Keeps the current SSO sign-in; --ignore-cache refetches them too but also
    /// starts a new device authorization
    /// Default: false (use the cached accounts and roles while they are fresh)
    #[arg(long, default_value_t = false)]
    pub refresh_list: bool,
}

/// Assuming a role in an account, by account and role or by alias
#[derive(Args)]
pub struct AssumeRoleArgs {
    #[command(flatten)]
    pub target: AssumeTarget,

    #[command(flatten)]
    pub session: RoleSessionArgs,

    /// AWS region to use for operations
    #[arg(short = ARG_SHORT_REGION, long)]
    pub region: Option<Region>,
}

/// How a listing is printed
#[derive(Args)]
pub struct FormatArgs {
    /// Output format type
    /// Options: json, text (default: text)
    #[arg(short = ARG_SHORT_OUTPUT, long, default_value_t = OutputFormat::Text)]
    pub output: OutputFormat,

    /// Remove column headers from output
    /// Default: false (include headers)
    #[arg(short = ARG_SHORT_NO_HEADERS, long, default_value_t = false)]
    pub no_headers: bool,

    /// Fields to exclude from output
    /// Comma-separated list of field names
    #[arg(short = ARG_SHORT_OMIT_FIELDS, long, value_delimiter = ',')]
    pub omit_fields: Vec<String>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Initialize AWS SSO configuration
    ///
    /// Creates or updates the AWS SSO configuration used by aws-auth.
    /// Stores settings in the specified (or default) configuration directory.
    /// Default location: $HOME/.aws-auth
    Init {
        /// SSO start URL for AWS Identity Center (e.g., https://my-company.awsapps.com/start)
        #[arg(long)]
        sso_start_url: Option<StartUrl>,

        /// AWS region where the SSO service is hosted (e.g., us-east-1)
        #[arg(long)]
        sso_region: Option<Region>,

        /// Interval between retry attempts, such as 5s or 1m (plain numbers are seconds)
        /// Default: 5s
        #[arg(long, alias = "retry-interval-seconds", value_parser = parse_duration)]
        retry_interval: Option<SignedDuration>,

        #[command(flatten)]
        config: ConfigDirArgs,

        /// Recreate configuration directory if it already exists
        /// Default: false (preserve existing configuration)
        #[arg(long, conflicts_with = "update", default_value_t = false)]
        recreate: bool,

        /// Update existing configuration if it already exists
        /// Default: false (preserve existing configuration)
        /// This option is mutually exclusive with recreate.
        #[arg(long, conflicts_with = "recreate", default_value_t = false)]
        update: bool,

        /// Threshold for creating a lock file to lock calls to create SSO token.
        /// This is used to prevent getting an IP ban from AWS when an automated process
        /// tries to get credentials without backing off.
        /// If locked use the aws-auth unlock command to unlock the process.
        /// Set to 0 to disable locking.
        /// Default: 5
        #[arg(long)]
        create_token_retry_threshold: Option<u64>,

        /// Automatically removes lock after this duration, such as 30m, 3h or 1d
        /// When the SSO token creation is locked due to exceeding the retry threshold,
        /// this setting determines how long the lock will remain active before being
        /// automatically removed. This prevents indefinite lockouts.
        /// Plain numbers are seconds. Set to 0 to disable lock decay.
        /// Default: 2h
        #[arg(long, alias = "create-token-lock-decay-seconds", value_parser = parse_duration)]
        create_token_lock_decay: Option<SignedDuration>,

        /// How long listed SSO accounts and roles are cached, such as 30m, 3h or 1d
        /// Use --refresh-list on a listing command to refresh early; logout clears the cache.
        /// Plain numbers are seconds. Set to 0 to disable caching.
        /// Default: 24h
        #[arg(long, value_parser = parse_duration)]
        account_cache_ttl: Option<SignedDuration>,

        /// Never try to open a browser during device authorization
        /// Prints the verification URL instead, for hosts with no browser of their own
        /// Pass --no-browser false to turn it back off; omitting it leaves the stored value alone
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        no_browser: Option<bool>,

        /// Where the SSO session and cached role credentials are stored
        /// Init fails if the OS keyring cannot be reached; pass file on such machines.
        /// Switching backends means one fresh sign-in.
        /// Default: keyring for a new config; a config without one uses file
        #[arg(long, value_enum)]
        cache_backend: Option<CacheBackend>,
    },

    #[clap(flatten)]
    Core(CoreCommands),

    /// Access AWS EKS clusters
    Eks {
        #[clap(subcommand)]
        subcommand: Eks,
    },

    /// Manage AWS account aliases
    ///
    /// Create, update, remove, or list aliases that map to an account ID and role, and
    /// optionally a region, for simplified credential access.
    Alias {
        #[clap(subcommand)]
        subcommand: Alias,
    },

    /// Manage AWS SSO accounts and roles
    ///
    /// List available accounts and roles accessible through AWS SSO.
    /// Helps users discover available resources within their organization.
    Sso {
        #[clap(subcommand)]
        subcommand: Sso,
    },

    /// Execute operations across multiple AWS accounts
    ///
    /// Run commands in sequential or parallel mode across multiple accounts and roles.
    /// Useful for multi-account administrative tasks.
    Batch {
        #[clap(subcommand)]
        subcommand: Batch,
    },

    /// Unlocks the create token process.
    /// Create Token retry lock is used to prevent getting an IP ban from AWS when an automated process
    /// tries to get credentials without backing off.
    Unlock {
        #[command(flatten)]
        config: ConfigDirArgs,
    },

    /// Logout from AWS SSO and clear cached credentials
    Logout {
        #[command(flatten)]
        config: ConfigDirArgs,

        /// Custom directory for storing SSO authentication tokens
        /// Default: Value specified for config-dir
        // The alias is the flag's name up to 0.9.0.
        #[arg(long, alias = "cache-dir")]
        sso_cache_dir: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
pub enum CoreCommands {
    /// Output AWS environment variables for credential access
    ///
    /// Prints environment variables (AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY, etc.)
    /// for use with shell evaluation (eval) to configure credentials in current shell.
    /// Or output credentials in the JSON format for programmatic access
    Eval {
        #[clap(flatten)]
        assume: AssumeRoleArgs,

        /// Output format
        #[arg(long, short=ARG_SHORT_OUTPUT, default_value_t=EvalOutputFormat::Eval)]
        output: EvalOutputFormat,

        /// Shell syntax of the eval output format, ignored with --output json
        #[arg(long, value_enum, default_value_t = EvalShell::NATIVE)]
        shell: EvalShell,
    },

    /// Execute a command with AWS credentials
    ///
    /// Runs the specified command with AWS credentials injected into its environment.
    /// Useful for running tools that require AWS authentication.
    Exec {
        #[clap(flatten)]
        assume: AssumeRoleArgs,

        /// Command and arguments to execute with AWS credentials
        /// Must be provided after -- separator
        /// Example: aws-auth exec -a 123456789012 -r AdminRole -- aws s3 ls
        #[arg(trailing_var_arg = true)]
        arguments: Vec<String>,
    },
}

impl CoreCommands {
    pub fn assume_role_args(&self) -> &AssumeRoleArgs {
        match self {
            CoreCommands::Eval { assume, .. } => assume,
            CoreCommands::Exec { assume, .. } => assume,
        }
    }
}

#[derive(Args)]
struct ClusterTargetInput {
    #[command(flatten)]
    assume_input: AssumeInput,

    /// Saved EKS context to use instead of account, role, cluster, region and SSO cache dir
    /// Manage contexts with aws-auth eks context
    #[arg(
        short = ARG_SHORT_CONTEXT,
        long,
        group = "AssumeInput",
        conflicts_with_all = ["account", "role", "alias", "cluster", "region", "sso_cache_dir"],
        value_parser = parse_context_name
    )]
    context: Option<ContextName>,

    /// Name of the EKS cluster
    #[arg(short = ARG_SHORT_CLUSTER, long, required_unless_present = "context")]
    cluster: Option<ClusterName>,

    /// AWS region of the EKS cluster
    /// Default: the alias's region; required without an alias, or if the alias has none
    #[arg(short = ARG_SHORT_REGION, long)]
    region: Option<Region>,
}

/// An EKS cluster named by a saved context, or given by who to sign in as, its name and region.
/// Without a region, the alias's applies.
#[derive(Clone, Debug, PartialEq)]
pub enum ClusterTarget {
    Context(ContextName),
    Direct {
        assume: AssumeTarget,
        cluster: ClusterName,
        region: Option<Region>,
    },
}

impl TryFrom<ClusterTargetInput> for ClusterTarget {
    type Error = clap::Error;

    fn try_from(input: ClusterTargetInput) -> Result<Self, Self::Error> {
        match input {
            ClusterTargetInput {
                context: Some(name),
                cluster: None,
                ..
            } => Ok(Self::Context(name)),
            ClusterTargetInput {
                assume_input,
                context: None,
                cluster: Some(cluster),
                region,
            } => Ok(Self::Direct {
                assume: assume_input.try_into()?,
                cluster,
                region,
            }),
            _ => Err(clap::Error::raw(
                ErrorKind::MissingRequiredArgument,
                "give --cluster, or --context\n",
            )),
        }
    }
}

args_via!(ClusterTarget, ClusterTargetInput);

/// Selects an EKS cluster by account, role, cluster and region, or by a saved context
#[derive(Args)]
pub struct EksTargetArgs {
    #[command(flatten)]
    pub cluster: ClusterTarget,

    #[command(flatten)]
    pub session: RoleSessionArgs,
}

/// Printing an EKS token, and where it is cached
#[derive(Args)]
pub struct EksTokenArgs {
    #[command(flatten)]
    pub target: EksTargetArgs,

    /// Directory for caching EKS authentication tokens
    /// Default: <Value specified for config-dir>/eks/tokens
    #[arg(long)]
    pub eks_cache_dir: Option<PathBuf>,

    /// Token expiration time, such as 5m or 10m (1s to 15m, the longest EKS accepts)
    /// Plain numbers are seconds.
    /// Default: 14m20s
    #[arg(long, alias = "eks-expiry-seconds", value_parser = parse_eks_expiry)]
    pub eks_expiry: Option<SignedDuration>,
}

/// Subcommands for EKS cluster access
#[derive(Subcommand)]
pub enum Eks {
    /// Print a Kubernetes ExecCredential holding an EKS token
    ///
    /// Used as the exec credential plugin of a kubeconfig, so kubectl authenticates
    /// via AWS IAM credentials.
    Token {
        #[clap(flatten)]
        token: EksTokenArgs,
    },

    /// Print a kubeconfig for an EKS cluster
    ///
    /// The kubeconfig authenticates through aws-auth eks token, so it holds no secret.
    Kubeconfig {
        #[clap(flatten)]
        target: EksTargetArgs,

        /// Default namespace of the kubeconfig context
        /// Overrides the namespace saved with the context
        #[arg(short = ARG_SHORT_NAMESPACE, long)]
        namespace: Option<Namespace>,
    },

    /// Execute a command against an EKS cluster
    ///
    /// Runs the command with KUBECONFIG set to the context's kubeconfig, or without a
    /// context to a temporary kubeconfig removed once the command exits.
    Exec {
        #[clap(flatten)]
        target: EksTargetArgs,

        /// Default namespace of the kubeconfig context
        /// Overrides the namespace saved with the context
        #[arg(short = ARG_SHORT_NAMESPACE, long)]
        namespace: Option<Namespace>,

        /// Command and arguments to execute
        /// Must be provided after -- separator
        /// Example: aws-auth eks exec -x prod -- kubectl get pods
        #[arg(trailing_var_arg = true, required = true)]
        arguments: Vec<String>,
    },

    /// Manage saved EKS contexts
    ///
    /// A context names an account, role, region and cluster, and keeps the cluster's
    /// endpoint and certificate authority in a kubeconfig under <config-dir>/eks/contexts,
    /// removed along with the context.
    Context {
        #[clap(subcommand)]
        subcommand: EksContext,
    },
}

/// Subcommands for EKS context management
#[derive(Subcommand)]
pub enum EksContext {
    /// Create or update a context
    ///
    /// Looks the cluster up with the given account and role, which checks the role can reach
    /// it, and saves its endpoint and certificate authority. The context's kubeconfigs sign in
    /// through the config and SSO cache directories given here.
    Set {
        #[clap(flatten)]
        assume: AssumeRoleArgs,

        /// Name of the context to create or update
        #[arg(value_parser = parse_context_name)]
        name: ContextName,

        /// Name of the EKS cluster
        #[arg(short = ARG_SHORT_CLUSTER, long)]
        cluster: ClusterName,

        /// Default namespace for kubeconfigs generated from this context
        #[arg(short = ARG_SHORT_NAMESPACE, long)]
        namespace: Option<Namespace>,

        /// Replace existing context if one exists with the same name
        /// Default: false (prevents accidental overwrites)
        #[arg(short = ARG_SHORT_OVERWRITE, long, default_value_t = false)]
        overwrite: bool,
    },

    /// Delete a context
    Unset {
        #[clap(flatten)]
        config: ConfigDirArgs,

        /// Name of the context to remove
        #[arg(value_parser = parse_context_name)]
        name: ContextName,
    },

    /// Display saved contexts
    List {
        #[clap(flatten)]
        config: ConfigDirArgs,

        #[clap(flatten)]
        formatting: FormatArgs,

        /// Pick a context interactively and print only its name
        /// The picker is drawn on the terminal through stderr
        #[arg(
            short = ARG_SHORT_SELECT,
            long,
            conflicts_with_all = ["output", "no_headers", "omit_fields"],
            default_value_t = false
        )]
        select: bool,

        /// With --select, print the path of the chosen context's kubeconfig instead
        #[arg(long, requires = "select", default_value_t = false)]
        path: bool,
    },

    /// Print the path of a context's kubeconfig
    ///
    /// Point KUBECONFIG at it. The file is read-only and removed with the context; a
    /// namespace other than the saved one gets a file of its own beside it.
    Path {
        #[clap(flatten)]
        config: ConfigDirArgs,

        /// Name of the context
        #[arg(value_parser = parse_context_name)]
        name: ContextName,

        /// Default namespace of the kubeconfig context
        /// Overrides the namespace saved with the context
        #[arg(short = ARG_SHORT_NAMESPACE, long)]
        namespace: Option<Namespace>,
    },

    /// Fetch the endpoint and certificate authority of saved contexts again
    Refresh {
        #[clap(flatten)]
        session: RoleSessionArgs,

        /// Contexts to refresh
        /// Default: every saved context
        #[arg(value_parser = parse_context_name)]
        names: Vec<ContextName>,
    },
}

impl EksContext {
    pub fn config_dir(&self) -> Option<&Path> {
        match self {
            EksContext::Set { assume, .. } => assume.session.sso.dirs.config_dir(),
            EksContext::Unset { config, .. }
            | EksContext::List { config, .. }
            | EksContext::Path { config, .. } => config.config_dir(),
            EksContext::Refresh { session, .. } => session.sso.dirs.config_dir(),
        }
    }
}

impl Eks {
    pub fn config_dir(&self) -> Option<&Path> {
        match self {
            Eks::Token { token } => token.target.session.sso.dirs.config_dir(),
            Eks::Kubeconfig { target, .. } | Eks::Exec { target, .. } => {
                target.session.sso.dirs.config_dir()
            }
            Eks::Context { subcommand } => subcommand.config_dir(),
        }
    }
}

/// Subcommands for alias management
#[derive(Subcommand)]
pub enum Alias {
    /// Create or update an alias for an AWS account and role, and optionally a region
    ///
    /// Maps a user-friendly name to a specific AWS account ID and IAM role, and
    /// optionally a region, for easier reference in subsequent commands.
    Set {
        #[clap(flatten)]
        config: ConfigDirArgs,

        /// Name of the alias to create or update
        alias: common::Alias,

        /// AWS Account ID to associate with this alias (12 digits)
        #[arg(short = ARG_SHORT_ACCOUNT, long)]
        account: AccountId,

        /// AWS IAM Role name to associate with this alias
        #[arg(short = ARG_SHORT_ROLE, long)]
        role: Role,

        /// AWS region to associate with this alias
        #[arg(short = ARG_SHORT_REGION, long)]
        region: Option<Region>,

        /// Replace existing alias if one exists with the same name
        /// Default: false (prevents accidental overwrites)
        #[arg(short = ARG_SHORT_OVERWRITE, long, default_value_t = false)]
        overwrite: bool,
    },

    /// Delete an alias
    ///
    /// Removes a previously created alias from configuration.
    Unset {
        #[clap(flatten)]
        config: ConfigDirArgs,

        /// Name of the alias to remove
        alias: common::Alias,
    },

    /// Display configured aliases
    ///
    /// Shows all defined aliases with their associated account IDs, roles and regions.
    List {
        #[clap(flatten)]
        config: ConfigDirArgs,

        /// Optional formatting arguments for the output
        #[clap(flatten)]
        formatting: FormatArgs,

        /// Pick an alias interactively and print only its name
        /// The picker is drawn on the terminal through stderr
        #[arg(
            short = ARG_SHORT_SELECT,
            long,
            conflicts_with_all = ["output", "no_headers", "omit_fields"],
            default_value_t = false
        )]
        select: bool,
    },
}

/// Subcommands for AWS SSO management
#[derive(Subcommand)]
pub enum Sso {
    /// Display available AWS accounts
    ///
    /// Lists all accounts accessible through AWS SSO with account IDs and names.
    ListAccounts {
        #[clap(flatten)]
        session: ListSessionArgs,

        /// Optional formatting arguments for the output
        #[clap(flatten)]
        formatting: FormatArgs,
    },

    /// Display available roles for a specific AWS account
    ///
    /// Lists all IAM roles available for the specified account through AWS SSO.
    ListAccountRoles {
        #[clap(flatten)]
        session: ListSessionArgs,

        /// AWS Account ID to list roles for (12 digits)
        #[arg(short = ARG_SHORT_ACCOUNT, long)]
        account: AccountId,

        /// Optional formatting arguments for the output
        #[clap(flatten)]
        formatting: FormatArgs,
    },
}

#[derive(clap::ValueEnum, Clone, Debug)]
pub enum OutputMode {
    /// Group like GNU parallel output is grouped by account, with a header for each account and its output below it (Header written to stderr).
    Group,
    /// Tag like GNU parallel output is prefixed with a tag for each account, so the output can be interleaved.
    Tag,
    /// Json output is one JSON object per line, one per account once it finishes, with the account ID, its role and result, and the command output.
    Json,
    /// Raw output is written as-is to parent stdout and stderr, with no additional formatting or tagging.
    /// The command inherits the terminal, so this cannot be combined with --output-dir.
    Raw,
    /// None output discards all output from the command, useful for commands that don't produce output or when only the exit code matters.
    None,
}

/// Selecting accounts for a batch run, and how it runs
#[derive(Args)]
pub struct BatchArgs {
    /// AWS Account IDs to target (comma-separated list)
    /// Ignored when using aliases or regex filters
    #[arg(short = ARG_SHORT_ACCOUNT, long)]
    pub account_ids: Option<Unique<AccountId>>,

    /// IAM roles to attempt in priority order (comma-separated list)
    /// First successful role will be used for operations
    #[arg(short = ARG_SHORT_ROLE, long)]
    pub role_order: Unique<Role>,

    /// Target accounts by configured aliases (comma-separated list)
    /// Only each alias's account is used: roles come from --role-order and regions from --regions
    #[arg(short = ARG_SHORT_ALIAS, long)]
    pub aliases: Option<Unique<common::Alias>>,

    /// Filter accounts by name using regular expression pattern
    #[arg(short = ARG_SHORT_ACCOUNT_FILTER_REGEX, long)]
    pub account_filter_regex: Option<String>,

    /// AWS region/s for operations (comma-separated list); every account runs in each
    #[arg(short = ARG_SHORT_REGION, long)]
    pub regions: Option<Unique<Region>>,

    /// Number of concurrent operations to perform (at least 1)
    /// Default: 1 (sequential processing)
    #[arg(short = ARG_SHORT_PARALLEL, long, default_value_t = 1, value_parser = clap::builder::RangedU64ValueParser::<usize>::new().range(1..))]
    pub parallel: usize,

    #[command(flatten)]
    pub session: ListSessionArgs,

    /// Show status and progress messages
    /// Default: false (Do not show operational logs)
    #[arg(short = ARG_SHORT_DEBUG, long, default_value_t = false)]
    pub debug: bool,
}

/// Batch commands for operations across multiple AWS accounts
#[derive(Subcommand)]
pub enum Batch {
    /// Execute a command across multiple AWS accounts
    ///
    /// Runs the specified command with appropriate credentials for each
    /// account that matches the filtering criteria.
    Exec {
        #[clap(flatten)]
        batch: BatchArgs,

        /// How per-account command output is written
        /// Options: group, tag, json, raw, none
        /// Default: group
        #[arg(short = ARG_SHORT_OUTPUT_MODE, long, value_enum, default_value_t = OutputMode::Group)]
        output_mode: OutputMode,

        /// Directory to save per-account output files, created if missing
        /// Written in addition to, and independently of, --output-mode
        /// Also holds results.jsonl with each account's status and run details
        /// Use with --output-mode none to write output only to this directory
        /// Cannot be combined with --output-mode raw
        #[arg(short = ARG_SHORT_OUTPUT_DIR, long)]
        output_dir: Option<PathBuf>,

        /// Stop dispatching further accounts as soon as one of them fails
        /// Accounts already in flight are allowed to finish, the rest are reported as skipped
        /// Any failed account exits non-zero with or without this flag
        /// Default: false
        #[arg(short = ARG_SHORT_FAIL_FAST, long, default_value_t = false)]
        fail_fast: bool,

        /// Treat a run where at least one account succeeded as a success
        /// Only a run in which every account failed exits non-zero
        /// Cannot be combined with --fail-fast, which stops at the first failure
        /// Default: false
        #[arg(
            short = ARG_SHORT_ALLOW_PARTIAL,
            long,
            conflicts_with = "fail_fast",
            default_value_t = false
        )]
        allow_partial: bool,

        /// Command and arguments to execute
        /// Must be provided after -- separator
        /// Example: aws-auth batch exec -A prod-account -r AdminRole -R eu-west-2 -- aws s3 ls
        #[arg(trailing_var_arg = true, required = true)]
        arguments: Vec<String>,
    },
}
impl Batch {
    pub fn batch_args(&self) -> &BatchArgs {
        match self {
            Batch::Exec { batch, .. } => batch,
        }
    }
}

impl Cli {
    /// Clap can only declare a conflict with an argument, not with one of its values, so the
    /// value conflicts are checked here after parsing.
    pub fn validate(self) -> Result<Self, clap::Error> {
        if let Commands::Batch {
            subcommand:
                Batch::Exec {
                    output_mode: OutputMode::Raw,
                    output_dir: Some(_),
                    ..
                },
        } = &self.command
        {
            let mut command = Self::command();
            command.build();
            let exec = command
                .find_subcommand_mut("batch")
                .and_then(|batch| batch.find_subcommand_mut("exec"))
                .expect("batch exec is a defined subcommand");
            return Err(exec.error(
                clap::error::ErrorKind::ArgumentConflict,
                "the argument '--output-mode raw' cannot be used with '--output-dir <OUTPUT_DIR>'",
            ));
        }
        Ok(self)
    }
}

// Tests were written by AI (Claude Opus 5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duration_takes_friendly_iso_or_plain_seconds() {
        assert_eq!(parse_duration("3h"), Ok(SignedDuration::from_hours(3)));
        assert_eq!(parse_duration("30m"), Ok(SignedDuration::from_mins(30)));
        assert_eq!(parse_duration("1h30m"), Ok(SignedDuration::from_mins(90)));
        assert_eq!(parse_duration("PT2H"), Ok(SignedDuration::from_hours(2)));
        assert_eq!(parse_duration("7200"), Ok(SignedDuration::from_hours(2)));
        assert_eq!(parse_duration("0"), Ok(SignedDuration::ZERO));
        assert_eq!(parse_duration("1d"), Ok(SignedDuration::from_hours(24)));
        assert!(
            parse_duration("1mo").is_err(),
            "a month has no fixed length"
        );
        assert!(parse_duration("soon").is_err());
    }

    #[test]
    fn a_repeated_item_is_kept_once_in_its_first_position() {
        let regions: Unique<Region> = "eu-west-2,us-east-1,eu-west-2".parse().unwrap();
        let regions: Vec<&str> = regions.iter().map(Region::as_str).collect();
        assert_eq!(regions, ["eu-west-2", "us-east-1"]);
    }

    #[test]
    fn one_malformed_item_rejects_the_list() {
        assert!("eu-west-2,eu-west2".parse::<Unique<Region>>().is_err());
        assert!(
            "eu-west-2,".parse::<Unique<Region>>().is_err(),
            "trailing comma"
        );
    }

    #[test]
    fn every_batch_list_drops_repeats() {
        let batch = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
            Commands::Batch {
                subcommand: Batch::Exec { batch, .. },
            } => batch,
            _ => unreachable!("a batch command was parsed"),
        };

        let by_account = batch(&[
            "aws-auth",
            "batch",
            "exec",
            "-a",
            "111111111111,222222222222,111111111111",
            "-r",
            "Admin,ReadOnly,Admin",
            "-R",
            "eu-west-2,eu-west-2",
            "--",
            "true",
        ]);
        let accounts: Vec<&str> = by_account
            .account_ids
            .iter()
            .flatten()
            .map(AccountId::as_str)
            .collect();
        assert_eq!(accounts, ["111111111111", "222222222222"]);
        assert_eq!(*by_account.role_order, ["Admin", "ReadOnly"]);
        assert_eq!(*by_account.regions.unwrap(), ["eu-west-2"]);

        let by_alias = batch(&[
            "aws-auth",
            "batch",
            "exec",
            "-A",
            "prod,np,prod",
            "-r",
            "Admin",
            "--",
            "true",
        ]);
        assert_eq!(*by_alias.aliases.unwrap(), ["prod", "np"]);
    }

    #[test]
    fn every_region_flag_is_validated() {
        let rejects = |args: &[&str]| {
            let err = Cli::try_parse_from(args)
                .err()
                .unwrap_or_else(|| panic!("{args:?} should be rejected"));
            assert_eq!(
                err.kind(),
                clap::error::ErrorKind::ValueValidation,
                "{args:?}"
            );
        };

        rejects(&["aws-auth", "eval", "-A", "np", "-R", "eu-west2"]);
        rejects(&["aws-auth", "init", "--sso-region", "eu-west2"]);
        rejects(&[
            "aws-auth", "eks", "token", "-A", "np", "-c", "main", "-R", "eu-west2",
        ]);
        rejects(&[
            "aws-auth", "batch", "exec", "-r", "admin", "-R", "eu-west2", "--", "true",
        ]);
    }

    #[test]
    fn alias_set_eval_exec_and_batch_take_an_optional_region() {
        for (args, trailing) in [
            (
                &["alias", "set", "np", "-a", "111111111111", "-r", "Admin"][..],
                &[][..],
            ),
            (&["eval", "-a", "111111111111", "-r", "Admin"], &[]),
            (&["exec", "-A", "np"], &["--", "true"]),
            (
                &["batch", "exec", "-A", "np", "-r", "Admin"],
                &["--", "true"],
            ),
        ] {
            let parse = |region: &[&str]| {
                Cli::try_parse_from(
                    ["aws-auth"]
                        .iter()
                        .chain(args)
                        .chain(region)
                        .chain(trailing),
                )
            };
            assert!(parse(&[]).is_ok(), "{args:?}");
            assert!(parse(&["-R", "eu-west-2"]).is_ok(), "{args:?}");
        }
    }

    #[test]
    fn the_eks_expiry_is_bounded_by_what_eks_accepts() {
        assert_eq!(parse_eks_expiry("1s"), Ok(SignedDuration::from_secs(1)));
        assert_eq!(parse_eks_expiry("15m"), Ok(SignedDuration::from_mins(15)));
        assert!(parse_eks_expiry("0").is_err());
        assert!(
            parse_eks_expiry("901").is_err(),
            "EKS rejects a token signed with an X-Amz-Expires above 900"
        );
        assert!(parse_eks_expiry("1h").is_err());
    }

    #[test]
    fn the_old_seconds_flags_still_parse() {
        let cli = Cli::try_parse_from([
            "aws-auth",
            "init",
            "--retry-interval-seconds",
            "10",
            "--create-token-lock-decay-seconds",
            "1800",
        ])
        .expect("the old flag names should be accepted");

        let Commands::Init {
            retry_interval,
            create_token_lock_decay,
            ..
        } = cli.command
        else {
            panic!("expected init");
        };
        assert_eq!(retry_interval, Some(SignedDuration::from_secs(10)));
        assert_eq!(create_token_lock_decay, Some(SignedDuration::from_mins(30)));
    }

    #[test]
    fn raw_output_cannot_be_combined_with_an_output_dir() {
        let parse = |args: &[&str]| {
            let base = [
                "aws-auth",
                "batch",
                "exec",
                "-r",
                "admin",
                "-R",
                "eu-west-2",
            ];
            Cli::try_parse_from(base.iter().chain(args).chain(&["--", "true"]))
                .and_then(Cli::validate)
        };

        let err = parse(&["-m", "raw", "-D", "out"])
            .err()
            .expect("raw with an output dir should be rejected");
        assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);

        assert!(parse(&["-m", "raw"]).is_ok());
        assert!(parse(&["-m", "none", "-D", "out"]).is_ok());
        assert!(parse(&["-D", "out"]).is_ok(), "the default mode is group");
    }

    #[test]
    fn alias_list_selects_with_the_same_short_flag_as_eks_contexts() {
        let parse =
            |args: &[&str]| Cli::try_parse_from(["aws-auth", "alias", "list"].iter().chain(args));

        let cli = parse(&["-s"]).expect("-s should parse");
        let Commands::Alias {
            subcommand: Alias::List { select, .. },
        } = cli.command
        else {
            panic!("expected alias list");
        };
        assert!(select);

        for formatting in [&["-o", "json"][..], &["-H"], &["-O", "role"]] {
            let args: Vec<&str> = ["--select"].iter().chain(formatting).copied().collect();
            let err = parse(&args)
                .err()
                .unwrap_or_else(|| panic!("--select with {formatting:?} should be rejected"));
            assert_eq!(err.kind(), clap::error::ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn the_eval_shell_defaults_to_the_platform_and_can_be_chosen() {
        let shell = |args: &[&str]| {
            let cli = Cli::try_parse_from(["aws-auth", "eval", "-A", "np"].iter().chain(args))
                .expect("eval should parse");
            let Commands::Core(CoreCommands::Eval { shell, .. }) = cli.command else {
                panic!("expected eval");
            };
            shell
        };

        assert_eq!(shell(&[]), EvalShell::NATIVE);
        assert_eq!(shell(&["--shell", "sh"]), EvalShell::Sh);
        assert_eq!(shell(&["--shell", "powershell"]), EvalShell::Powershell);
        assert_eq!(
            shell(&["-o", "json", "--shell", "sh"]),
            EvalShell::Sh,
            "ignored with json rather than rejected"
        );
    }

    fn parse_eks(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(["aws-auth", "eks"].iter().chain(args))
    }

    fn parse_eks_target(subcommand: &str, target: &[&str]) -> Result<Cli, clap::Error> {
        let trailing: &[&str] = if subcommand == "exec" {
            &["--", "true"]
        } else {
            &[]
        };
        let args: Vec<&str> = [subcommand]
            .iter()
            .chain(target)
            .chain(trailing)
            .copied()
            .collect();
        parse_eks(&args)
    }

    fn eks_command(cli: Cli) -> Eks {
        let Commands::Eks { subcommand } = cli.command else {
            panic!("expected eks");
        };
        subcommand
    }

    const TARGET_SUBCOMMANDS: [&str; 3] = ["token", "kubeconfig", "exec"];

    #[test]
    fn a_token_is_only_printed_by_the_token_subcommand() {
        let target = [
            "--account",
            "111111111111",
            "--role",
            "Admin",
            "--region",
            "eu-west-1",
            "--cluster",
            "prod",
        ];
        assert!(
            parse_eks(&target).is_err(),
            "the bare eks form was removed in favour of eks token"
        );

        let Eks::Token { token } = eks_command(parse_eks_target("token", &target).unwrap()) else {
            panic!("expected eks token");
        };
        assert_eq!(
            token.target.cluster,
            ClusterTarget::Direct {
                assume: AssumeTarget::Direct {
                    account: "111111111111".parse().unwrap(),
                    role: "Admin".parse().unwrap(),
                },
                cluster: "prod".parse().unwrap(),
                region: Some("eu-west-1".parse().unwrap()),
            }
        );
    }

    #[test]
    fn bare_eks_shows_help() {
        let err = parse_eks(&[]).err().expect("bare eks should not run");
        assert_eq!(
            err.kind(),
            clap::error::ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        );
    }

    #[test]
    fn eks_flags_cannot_precede_a_subcommand() {
        assert!(parse_eks(&["-c", "prod", "exec", "-x", "np", "--", "true"]).is_err());
    }

    #[test]
    fn a_context_alone_selects_the_cluster() {
        for subcommand in TARGET_SUBCOMMANDS {
            let cli = parse_eks_target(subcommand, &["-x", "np"])
                .unwrap_or_else(|err| panic!("{subcommand}: {err}"));
            assert!(matches!(
                eks_command(cli),
                Eks::Token { .. } | Eks::Kubeconfig { .. } | Eks::Exec { .. }
            ));
        }
    }

    #[test]
    fn a_context_conflicts_with_the_flags_it_replaces() {
        let replaced: [&[&str]; 5] = [
            &["-a", "111111111111", "-r", "Admin"],
            &["-A", "prod"],
            &["-c", "prod"],
            &["-R", "eu-west-1"],
            &["--sso-cache-dir", "/sso"],
        ];
        for subcommand in TARGET_SUBCOMMANDS {
            for flags in replaced {
                let target: Vec<&str> = ["-x", "np"].iter().chain(flags).copied().collect();
                let err = parse_eks_target(subcommand, &target)
                    .err()
                    .unwrap_or_else(|| panic!("{subcommand} {flags:?} should conflict"));
                assert_eq!(
                    err.kind(),
                    clap::error::ErrorKind::ArgumentConflict,
                    "{subcommand} {flags:?}"
                );
            }
        }
    }

    #[test]
    fn without_a_context_the_cluster_and_role_are_required() {
        for subcommand in TARGET_SUBCOMMANDS {
            assert!(
                parse_eks_target(subcommand, &["-A", "prod"]).is_err(),
                "{subcommand} without --cluster"
            );
            assert!(
                parse_eks_target(subcommand, &["-c", "prod"]).is_err(),
                "{subcommand} without an account, alias or context"
            );
            assert!(
                parse_eks_target(subcommand, &["-A", "prod", "-c", "prod"]).is_ok(),
                "{subcommand} with an alias and cluster"
            );
        }
    }

    #[test]
    fn a_namespace_is_taken_wherever_a_kubeconfig_is_made() {
        for subcommand in ["kubeconfig", "exec"] {
            assert!(parse_eks_target(subcommand, &["-x", "np", "-n", "apps"]).is_ok());
            assert!(
                parse_eks_target(subcommand, &["-A", "prod", "-c", "prod", "-n", "apps"]).is_ok()
            );
        }
        assert!(
            parse_eks(&[
                "context", "set", "np", "-A", "prod", "-c", "prod", "-n", "apps"
            ])
            .is_ok()
        );
        assert!(
            parse_eks_target("token", &["-x", "np", "-n", "apps"]).is_err(),
            "an ExecCredential has no namespace"
        );
    }

    #[test]
    fn selecting_a_context_cannot_be_formatted() {
        assert!(parse_eks(&["context", "list", "-s"]).is_ok());
        assert!(parse_eks(&["context", "list", "-s", "-o", "json"]).is_err());
        assert!(parse_eks(&["context", "list", "-s", "-H"]).is_err());
    }

    #[test]
    fn the_sso_cache_dir_is_only_chosen_when_a_context_is_set() {
        assert!(parse_eks(&["context", "path", "np", "--sso-cache-dir", "/sso"]).is_err());
        assert!(parse_eks(&["context", "list", "-s", "--sso-cache-dir", "/sso"]).is_err());
        assert!(
            parse_eks(&[
                "context",
                "set",
                "np",
                "-A",
                "prod",
                "-c",
                "np",
                "--sso-cache-dir",
                "/sso"
            ])
            .is_ok()
        );
    }

    #[test]
    fn logout_takes_the_sso_cache_dir_under_its_old_name_too() {
        for flag in ["--sso-cache-dir", "--cache-dir"] {
            let cli = Cli::try_parse_from(["aws-auth", "logout", flag, "/sso"]).unwrap();
            let Commands::Logout { sso_cache_dir, .. } = cli.command else {
                unreachable!("a logout command was parsed")
            };
            assert_eq!(sso_cache_dir.as_deref(), Some(Path::new("/sso")), "{flag}");
        }
    }

    #[test]
    fn a_path_is_printed_only_for_a_selected_context() {
        assert!(parse_eks(&["context", "list", "-s", "--path"]).is_ok());
        assert!(parse_eks(&["context", "list", "--path"]).is_err());
    }

    #[test]
    fn context_names_are_folded_to_lowercase_when_parsed() {
        let Eks::Context {
            subcommand: EksContext::Unset { name, .. },
        } = eks_command(parse_eks(&["context", "unset", "NP"]).unwrap())
        else {
            panic!("expected context unset");
        };
        assert_eq!(name.as_str(), "np");

        let Eks::Kubeconfig { target, .. } =
            eks_command(parse_eks_target("kubeconfig", &["-x", "Np"]).unwrap())
        else {
            panic!("expected kubeconfig");
        };
        assert_eq!(
            target.cluster,
            ClusterTarget::Context("np".parse().unwrap())
        );
    }

    #[test]
    fn names_that_become_paths_are_checked_when_parsed() {
        assert!(parse_eks(&["context", "path", "np", "-n", "kube-system"]).is_ok());
        assert!(parse_eks(&["context", "path", "../np"]).is_err());
        assert!(parse_eks(&["context", "path", "np", "-n", "../x"]).is_err());
        assert!(parse_eks(&["context", "unset", ".hidden"]).is_err());
        assert!(parse_eks_target("kubeconfig", &["-x", "a/b"]).is_err());
    }

    #[test]
    fn the_command_line_definition_is_valid() {
        // clap panics at runtime on a malformed definition, such as two arguments sharing a
        // short flag, so this asserts the whole tree is well formed.
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    fn walk(command: &clap::Command, visit: &mut impl FnMut(&clap::Arg)) {
        command.get_arguments().for_each(&mut *visit);
        for subcommand in command.get_subcommands() {
            walk(subcommand, visit);
        }
    }

    /// The batch commands take list forms of concepts the single-account commands take one of,
    /// so one letter covers each of these families rather than one long flag.
    const SHORT_FLAG_FAMILIES: [&[&str]; 4] = [
        &["account", "account-ids"],
        &["role", "role-order"],
        &["alias", "aliases"],
        &["region", "regions"],
    ];

    fn same_family(one: &str, other: &str) -> bool {
        SHORT_FLAG_FAMILIES
            .iter()
            .any(|family| family.contains(&one) && family.contains(&other))
    }

    #[test]
    fn a_short_flag_means_the_same_long_flag_everywhere() {
        use clap::CommandFactory;
        use std::collections::HashMap;

        let mut owner: HashMap<char, String> = HashMap::new();
        let mut clashes: Vec<String> = Vec::new();
        walk(&Cli::command(), &mut |arg| {
            let (Some(short), Some(long)) = (arg.get_short(), arg.get_long()) else {
                return;
            };
            match owner.get(&short) {
                Some(owned) if owned != long && !same_family(owned, long) => {
                    clashes.push(format!("-{short} is --{owned} and --{long}"));
                }
                Some(_) => {}
                None => {
                    owner.insert(short, long.to_string());
                }
            }
        });

        assert!(clashes.is_empty(), "{}", clashes.join("; "));
    }

    #[test]
    fn no_argument_carries_a_short_alias() {
        use clap::CommandFactory;

        let mut aliased: Vec<String> = Vec::new();
        walk(&Cli::command(), &mut |arg| {
            if arg.get_all_short_aliases().is_some_and(|a| !a.is_empty()) {
                aliased.push(format!(
                    "--{}",
                    arg.get_long().unwrap_or(arg.get_id().as_str())
                ));
            }
        });

        assert!(
            aliased.is_empty(),
            "a short alias is a second letter for one flag, which the convention rules out: {}",
            aliased.join(", ")
        );
    }
}
