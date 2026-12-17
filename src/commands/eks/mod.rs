mod cache;
mod context;
mod context_files;
mod context_manager;
mod kubeconfig;
mod names;
mod sign;
mod token;

pub use names::{ContextName, Namespace};

use crate::alias_providers::build_alias_provider;
use crate::aws::eks::{EksApi, EksSdkAdapter};
use crate::aws_sso::{AwsSsoManagerError, ConfigError, build_sso_mgr_cached};
use crate::cmd::{Eks, EksTargetArgs, RoleSessionArgs};
use crate::utils::{private_fs, process, resolve_assume_identifier, resolve_config_dir};
use aws_config::Region;
use aws_sdk_eks::operation::describe_cluster::{DescribeClusterError, DescribeClusterInput};
use aws_sdk_ssooidc::config::Credentials;
use aws_smithy_runtime_api::client::result::SdkError;
use aws_smithy_runtime_api::http::Response;
use context_manager::{Cluster, ClusterEndpoint, ContextManager, SavedContext};
use kubeconfig::{KubeconfigInputs, SsoDirs};
use std::fs;
use std::io;
use std::path::Path;
use token::TokenInputs;

/// The token command of a printed kubeconfig, found on PATH so the file stays portable. A
/// context's kubeconfigs run the binary saved with the context instead, and direct exec's
/// per-run kubeconfig the running one, so the plugin is the binary that just signed in.
const BINARY_NAME: &str = env!("CARGO_BIN_NAME");

const EKS_DIR: &str = "eks";
const TOKENS_DIR: &str = "tokens";
const CONTEXTS_DIR: &str = "contexts";
const EXEC_DIR: &str = "exec";
const EXEC_KUBECONFIG_PREFIX: &str = "exec-kubeconfig-";
const EXEC_KUBECONFIG_TTL: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

pub fn create_dirs(config_dir: &Path) -> io::Result<()> {
    for dir in [TOKENS_DIR, CONTEXTS_DIR, EXEC_DIR] {
        private_fs::create_dir_all(&config_dir.join(EKS_DIR).join(dir))?;
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error loading config: {0}")]
    Config(#[from] ConfigError),
    #[error("Error resolving assume identifier: {0}")]
    AssumeIdResolver(String),
    #[error("Error resolving SSO credentials: {0}")]
    AwsSso(Box<AwsSsoManagerError>),
    #[error("EKS auth signing error: {0}")]
    EksRequestSign(#[from] sign::Error),
    #[error("Invalid or missing cache error: {0}")]
    Cache(io::Error),
    #[error("Invalid credential json: {0}")]
    Serde(serde_json::Error),
    #[error("Error loading EKS contexts: {0}")]
    ContextStore(io::Error),
    #[error("EKS context {0} not found")]
    ContextNotFound(String),
    #[error("EKS context {0} already exists, set overwrite flag to overwrite existing context")]
    ContextAlreadyExists(String),
    #[error("No EKS contexts saved, add one with aws-auth eks context set")]
    NoContexts,
    #[error("Error selecting EKS context: {0}")]
    Select(dialoguer::Error),
    #[error("No EKS context selected")]
    NothingSelected,
    #[error("Selecting an EKS context needs a terminal on stderr")]
    NotATerminal,
    #[error("Error describing EKS cluster {0}: {1}")]
    DescribeCluster(String, Box<SdkError<DescribeClusterError, Response>>),
    #[error("EKS cluster {0} has no endpoint or certificate authority yet")]
    ClusterNotReady(String),
    #[error("Failed to refresh EKS contexts: {0}")]
    RefreshFailed(String),
    #[error("Unknown --omit-fields value(s): {0}")]
    UnknownOmitFields(String),
    #[error("Error formating contexts list using json output: {0}")]
    JsonFormatter(serde_json::Error),
    #[error("Error locating the aws-auth executable: {0}")]
    CurrentExe(io::Error),
    #[error("Error writing kubeconfig: {0}")]
    KubeconfigFile(io::Error),
    #[error("Error making the SSO directories absolute: {0}")]
    SsoDirs(io::Error),
    #[error("Error executing command: {0}")]
    CmdExec(#[from] process::Error),
}

impl From<AwsSsoManagerError> for Error {
    fn from(value: AwsSsoManagerError) -> Self {
        Self::AwsSso(Box::new(value))
    }
}

/// The cluster the arguments name, resolved once: a saved context brings its endpoint, while a
/// cluster given directly has its endpoint described when a kubeconfig needs it.
enum ResolvedTarget<'a> {
    Context {
        name: &'a ContextName,
        saved: SavedContext,
        sso_dirs: SsoDirs,
    },
    Direct {
        cluster: Cluster,
        sso_dirs: SsoDirs,
    },
}

impl ResolvedTarget<'_> {
    fn cluster(&self) -> &Cluster {
        match self {
            ResolvedTarget::Context { saved, .. } => &saved.cluster,
            ResolvedTarget::Direct { cluster, .. } => cluster,
        }
    }

    fn sso_dirs(&self) -> &SsoDirs {
        match self {
            ResolvedTarget::Context { sso_dirs, .. } | ResolvedTarget::Direct { sso_dirs, .. } => {
                sso_dirs
            }
        }
    }

    fn namespace(&self, flag: Option<Namespace>) -> Option<Namespace> {
        match self {
            ResolvedTarget::Context { saved, .. } => flag.or_else(|| saved.namespace.clone()),
            ResolvedTarget::Direct { .. } => flag,
        }
    }
}

fn resolve<'a>(args: &'a EksTargetArgs, config_dir: &Path) -> Result<ResolvedTarget<'a>, Error> {
    match (&args.context, &args.cluster) {
        (Some(name), _) => {
            let saved = ContextManager::new(config_dir).get(name)?;
            let sso_dirs = SsoDirs::new(Some(config_dir), saved.sso_cache_dir.as_deref())
                .map_err(Error::SsoDirs)?;
            Ok(ResolvedTarget::Context {
                name,
                saved,
                sso_dirs,
            })
        }
        (None, Some(cluster)) => {
            let mut alias_provider = build_alias_provider(config_dir);
            let identity = resolve_assume_identifier(&mut alias_provider, &args.assume_input)
                .map_err(|err| Error::AssumeIdResolver(err.to_string()))?;
            Ok(ResolvedTarget::Direct {
                cluster: Cluster {
                    account: identity.account.to_string(),
                    role: identity.role.to_string(),
                    region: args.region.clone(),
                    name: cluster.clone(),
                },
                sso_dirs: SsoDirs::from_args(&args.session.sso.dirs).map_err(Error::SsoDirs)?,
            })
        }
        (None, None) => unreachable!("Clap requires --cluster unless --context is given"),
    }
}

fn ensure_signed_in(
    session: &RoleSessionArgs,
    config_dir: &Path,
    target: &ResolvedTarget,
) -> Result<(), Error> {
    let mut sso_manager = build_sso_mgr_cached(config_dir, target.sso_dirs().sso_cache_dir())?;
    Ok(sso_manager.ensure_signed_in(session.sso.ignore_cache)?)
}

fn assume_role(
    session: &RoleSessionArgs,
    config_dir: &Path,
    target: &ResolvedTarget,
) -> Result<Credentials, Error> {
    let mut sso_manager = build_sso_mgr_cached(config_dir, target.sso_dirs().sso_cache_dir())?;
    let cluster = target.cluster();
    Ok(sso_manager.assume_role(
        &cluster.account,
        &cluster.role,
        session.refresh_sts_token,
        session.sso.ignore_cache,
    )?)
}

fn describe_endpoint(api: &impl EksApi, cluster: &str) -> Result<ClusterEndpoint, Error> {
    let output = api
        .describe_cluster(
            DescribeClusterInput::builder()
                .name(cluster)
                .build()
                .expect("SDK input builders check no fields, so building cannot fail"),
        )
        .map_err(|err| Error::DescribeCluster(cluster.to_string(), err))?;
    let found = output.cluster();
    match (
        found.and_then(|c| c.endpoint()),
        found
            .and_then(|c| c.certificate_authority())
            .and_then(|ca| ca.data()),
    ) {
        (Some(endpoint), Some(data)) => Ok(ClusterEndpoint {
            url: endpoint.to_string(),
            certificate_authority_data: data.to_string(),
        }),
        _ => Err(Error::ClusterNotReady(cluster.to_string())),
    }
}

fn render_kubeconfig<F>(
    resolved: &ResolvedTarget,
    namespace: Option<Namespace>,
    command: &str,
    credential_resolver: F,
) -> Result<String, Error>
where
    F: FnOnce() -> Result<Credentials, Error>,
{
    let cluster = resolved.cluster();
    let (kubeconfig_name, endpoint) = match resolved {
        ResolvedTarget::Context { name, saved, .. } => (name.as_str(), saved.endpoint.clone()),
        ResolvedTarget::Direct { .. } => {
            let region = Region::new(cluster.region.clone());
            let api = EksSdkAdapter::new(region, credential_resolver()?);
            (
                cluster.name.as_str(),
                describe_endpoint(&api, &cluster.name)?,
            )
        }
    };
    let namespace = resolved.namespace(namespace);
    Ok(kubeconfig::render(&KubeconfigInputs {
        kubeconfig_name,
        cluster,
        endpoint: &endpoint,
        namespace: namespace.as_ref().map(Namespace::as_str),
        command,
        sso_dirs: resolved.sso_dirs(),
    }))
}

fn exec_with_context(
    config_dir: &Path,
    name: &ContextName,
    namespace: Option<&Namespace>,
    arguments: &[String],
) -> Result<i32, Error> {
    let path = ContextManager::new(config_dir).kubeconfig(name, namespace)?;
    Ok(process::run_with_env(arguments, [("KUBECONFIG", &path)])?)
}

/// Best effort: removes files named `prefix*` in `dir` that are untouched for longer than
/// `untouched_for` and pass `removable`. Only long untouched files are considered, which keeps
/// this away from any file another process is still using.
fn remove_stale_files(
    dir: &Path,
    prefix: &str,
    untouched_for: std::time::Duration,
    removable: impl Fn(&Path) -> bool,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Only files the caller writes: skips the temp files another process may be part way
        // through renaming into place, and anything else that shares the directory.
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix));
        let untouched = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > untouched_for);
        if ours && untouched && path.is_file() && removable(&path) {
            let _ = fs::remove_file(&path);
        }
    }
}

fn exec_with_temp_kubeconfig(
    config_dir: &Path,
    resolved: &ResolvedTarget,
    namespace: Option<Namespace>,
    credentials: Credentials,
    arguments: &[String],
) -> Result<i32, Error> {
    let current_exe = std::env::current_exe().map_err(Error::CurrentExe)?;
    let kubeconfig =
        render_kubeconfig(resolved, namespace, &current_exe.to_string_lossy(), || {
            Ok(credentials)
        })?;
    let dir = config_dir.join(EKS_DIR).join(EXEC_DIR);
    let path = dir.join(format!(
        "{EXEC_KUBECONFIG_PREFIX}{}.json",
        std::process::id()
    ));
    private_fs::create_dir_all(&dir)
        .and_then(|()| private_fs::write_atomic(&path, kubeconfig.as_bytes()))
        .map_err(Error::KubeconfigFile)?;
    // A run killed by a signal never removes its own kubeconfig.
    remove_stale_files(&dir, EXEC_KUBECONFIG_PREFIX, EXEC_KUBECONFIG_TTL, |_| true);
    let result = process::run_with_env(arguments, [("KUBECONFIG", &path)]);
    let _ = fs::remove_file(&path);
    Ok(result?)
}

pub fn exec_eks(command: Eks) -> Result<(), Error> {
    let config_dir = resolve_config_dir(command.config_dir())?;
    match command {
        Eks::Token { token } => {
            let target = &token.target;
            let resolved = resolve(target, &config_dir)?;
            let eks_cache_dir = token
                .eks_cache_dir
                .clone()
                .unwrap_or_else(|| config_dir.join(EKS_DIR).join(TOKENS_DIR));
            token::exec_token(
                || assume_role(&target.session, &config_dir, &resolved),
                TokenInputs {
                    cluster: resolved.cluster(),
                    eks_cache_dir: &eks_cache_dir,
                    expiry: token.eks_expiry,
                },
            )
        }
        Eks::Kubeconfig { target, namespace } => {
            let resolved = resolve(&target, &config_dir)?;
            let kubeconfig = render_kubeconfig(&resolved, namespace, BINARY_NAME, || {
                assume_role(&target.session, &config_dir, &resolved)
            })?;
            println!("{kubeconfig}");
            Ok(())
        }
        Eks::Exec {
            target,
            namespace,
            arguments,
        } => {
            let resolved = resolve(&target, &config_dir)?;
            let exit_code = match &resolved {
                ResolvedTarget::Context { name, .. } => {
                    ensure_signed_in(&target.session, &config_dir, &resolved)?;
                    exec_with_context(&config_dir, name, namespace.as_ref(), &arguments)?
                }
                ResolvedTarget::Direct { .. } => {
                    let credentials = assume_role(&target.session, &config_dir, &resolved)?;
                    exec_with_temp_kubeconfig(
                        &config_dir,
                        &resolved,
                        namespace,
                        credentials,
                        &arguments,
                    )?
                }
            };
            std::process::exit(exit_code)
        }
        Eks::Context { subcommand } => context::exec_context(subcommand, &config_dir),
    }
}

// Tests were written by AI (Claude Opus 5.5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    fn cluster() -> Cluster {
        Cluster {
            account: "111111111111".to_string(),
            role: "Admin".to_string(),
            region: "eu-west-2".to_string(),
            name: "np-london".to_string(),
        }
    }

    fn from_context<'a>(name: &'a ContextName, namespace: Option<&str>) -> ResolvedTarget<'a> {
        ResolvedTarget::Context {
            name,
            saved: SavedContext {
                cluster: cluster(),
                namespace: namespace.map(|ns| ns.parse().unwrap()),
                sso_cache_dir: None,
                binary: std::path::PathBuf::from("/usr/local/bin/aws-auth"),
                endpoint: ClusterEndpoint {
                    url: "https://example".to_string(),
                    certificate_authority_data: "Q0E=".to_string(),
                },
            },
            sso_dirs: SsoDirs::new(None, None).unwrap(),
        }
    }

    fn flag(namespace: &str) -> Option<Namespace> {
        Some(namespace.parse().unwrap())
    }

    #[test]
    fn only_long_untouched_files_with_the_prefix_are_removed() {
        let dir = crate::utils::test_support::TempDir::new("eks-exec-prune");
        fs::create_dir_all(dir.path()).unwrap();
        let aged = |name: &str, age: std::time::Duration| {
            let path = dir.join(name);
            fs::write(&path, "{}").unwrap();
            fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - age)
                .unwrap();
            path
        };
        let day = std::time::Duration::from_secs(24 * 60 * 60);
        let stale = aged("exec-kubeconfig-1.json", 8 * day);
        let running = aged("exec-kubeconfig-2.json", day);
        let other = aged("other.json", 8 * day);
        let kept = aged("exec-kubeconfig-3.json", 8 * day);

        remove_stale_files(dir.path(), "exec-kubeconfig-", 7 * day, |path| path != kept);

        assert!(!stale.exists());
        assert!(running.exists(), "a recent run may still be using it");
        assert!(other.exists(), "only files with the prefix are removed");
        assert!(kept.exists(), "the caller's check is honoured");
    }

    #[test]
    fn the_namespace_flag_beats_the_saved_default() {
        let name = "np".parse().unwrap();
        let namespace = from_context(&name, Some("saved")).namespace(flag("flag"));
        assert_eq!(namespace, flag("flag"));
    }

    #[test]
    fn the_saved_namespace_is_used_without_a_flag() {
        let name = "np".parse().unwrap();
        let namespace = from_context(&name, Some("saved")).namespace(None);
        assert_eq!(namespace, flag("saved"));
    }

    #[test]
    fn neither_leaves_the_namespace_unset() {
        let name = "np".parse().unwrap();
        assert_eq!(from_context(&name, None).namespace(None), None);
        let direct = ResolvedTarget::Direct {
            cluster: cluster(),
            sso_dirs: SsoDirs::new(None, None).unwrap(),
        };
        assert_eq!(direct.namespace(None), None);
    }
}
