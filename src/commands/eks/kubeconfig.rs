use super::context_manager::{Cluster, ClusterEndpoint};
use super::sign::DEFAULT_EXEC_CREDENTIALS_API_VERSION;
use crate::cmd::SsoDirsArgs;
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
struct Kubeconfig<'a> {
    #[serde(rename = "apiVersion")]
    api_version: &'static str,
    kind: &'static str,
    clusters: [NamedCluster<'a>; 1],
    contexts: [NamedContext<'a>; 1],
    users: [NamedUser<'a>; 1],
    #[serde(rename = "current-context")]
    current_context: &'a str,
}

#[derive(Serialize)]
struct NamedCluster<'a> {
    name: &'a str,
    cluster: ClusterEntry<'a>,
}

#[derive(Serialize)]
struct ClusterEntry<'a> {
    server: &'a str,
    #[serde(rename = "certificate-authority-data")]
    certificate_authority_data: &'a str,
}

#[derive(Serialize)]
struct NamedContext<'a> {
    name: &'a str,
    context: ContextEntry<'a>,
}

#[derive(Serialize)]
struct ContextEntry<'a> {
    cluster: &'a str,
    user: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    namespace: Option<&'a str>,
}

#[derive(Serialize)]
struct NamedUser<'a> {
    name: &'a str,
    user: UserEntry<'a>,
}

#[derive(Serialize)]
struct UserEntry<'a> {
    exec: ExecEntry<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecEntry<'a> {
    api_version: &'static str,
    command: &'a str,
    args: Vec<String>,
    interactive_mode: &'static str,
    provide_cluster_info: bool,
}

/// The config and SSO cache directories, only ever held absolute: a kubeconfig hands them to
/// aws-auth eks token, which kubectl runs from its own working directory.
pub struct SsoDirs {
    config_dir: Option<PathBuf>,
    sso_cache_dir: Option<PathBuf>,
}

impl SsoDirs {
    pub fn new(config_dir: Option<&Path>, sso_cache_dir: Option<&Path>) -> io::Result<Self> {
        Ok(Self {
            config_dir: config_dir.map(std::path::absolute).transpose()?,
            sso_cache_dir: sso_cache_dir.map(std::path::absolute).transpose()?,
        })
    }

    pub fn from_args(dirs: &SsoDirsArgs) -> io::Result<Self> {
        Self::new(dirs.config_dir(), dirs.sso_cache_dir())
    }

    pub fn sso_cache_dir(&self) -> Option<&Path> {
        self.sso_cache_dir.as_deref()
    }
}

pub struct KubeconfigInputs<'a> {
    pub kubeconfig_name: &'a str,
    pub cluster: &'a Cluster,
    pub endpoint: &'a ClusterEndpoint,
    pub namespace: Option<&'a str>,
    pub command: &'a str,
    pub sso_dirs: &'a SsoDirs,
}

fn token_args(cluster: &Cluster, sso_dirs: &SsoDirs) -> Vec<String> {
    let mut args: Vec<String> = [
        "eks",
        "token",
        "--account",
        cluster.account.as_str(),
        "--role",
        cluster.role.as_str(),
        "--region",
        cluster.region.as_str(),
        "--cluster",
        cluster.name.as_str(),
    ]
    .map(String::from)
    .into();
    if let Some(config_dir) = &sso_dirs.config_dir {
        args.extend(["--config-dir".to_string(), config_dir.display().to_string()]);
    }
    if let Some(sso_cache_dir) = &sso_dirs.sso_cache_dir {
        args.extend([
            "--sso-cache-dir".to_string(),
            sso_cache_dir.display().to_string(),
        ]);
    }
    args
}

pub fn render(inputs: &KubeconfigInputs) -> String {
    let name = inputs.kubeconfig_name;
    let kubeconfig = Kubeconfig {
        api_version: "v1",
        kind: "Config",
        clusters: [NamedCluster {
            name,
            cluster: ClusterEntry {
                server: &inputs.endpoint.url,
                certificate_authority_data: &inputs.endpoint.certificate_authority_data,
            },
        }],
        contexts: [NamedContext {
            name,
            context: ContextEntry {
                cluster: name,
                user: name,
                namespace: inputs.namespace,
            },
        }],
        users: [NamedUser {
            name,
            user: UserEntry {
                exec: ExecEntry {
                    api_version: DEFAULT_EXEC_CREDENTIALS_API_VERSION,
                    command: inputs.command,
                    args: token_args(inputs.cluster, inputs.sso_dirs),
                    interactive_mode: "IfAvailable",
                    provide_cluster_info: false,
                },
            },
        }],
        current_context: name,
    };
    serde_json::to_string_pretty(&kubeconfig).expect("a kubeconfig of strings always serializes")
}

// Tests were written by AI (Claude Opus 5.5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn sso_dirs(config_dir: Option<&str>, sso_cache_dir: Option<&str>) -> SsoDirs {
        SsoDirs::new(config_dir.map(Path::new), sso_cache_dir.map(Path::new)).unwrap()
    }

    fn cluster() -> Cluster {
        Cluster {
            account: "011111111111".parse().unwrap(),
            role: "Admin".parse().unwrap(),
            region: "eu-west-2".parse().unwrap(),
            name: "np-london".parse().unwrap(),
        }
    }

    fn endpoint() -> ClusterEndpoint {
        ClusterEndpoint {
            url: "https://example.eks.amazonaws.com".to_string(),
            certificate_authority_data: "Q0E=".to_string(),
        }
    }

    fn render_value(namespace: Option<&str>, sso_dirs: &SsoDirs) -> Value {
        let cluster = cluster();
        let endpoint = endpoint();
        let rendered = render(&KubeconfigInputs {
            kubeconfig_name: "np",
            cluster: &cluster,
            endpoint: &endpoint,
            namespace,
            command: "aws-auth",
            sso_dirs,
        });
        serde_json::from_str(&rendered).unwrap()
    }

    #[test]
    fn the_plugin_args_parse_back_to_the_same_token_request() {
        use crate::cmd::{Cli, Commands, Eks};
        use crate::common::{AccountId, ClusterName, Role};
        use clap::Parser;

        let cluster = cluster();
        let args = token_args(&cluster, &sso_dirs(Some("/config"), Some("/sso")));
        let cli = Cli::try_parse_from(std::iter::once("aws-auth".to_string()).chain(args))
            .unwrap_or_else(|err| panic!("{err}"));
        let Commands::Eks {
            subcommand: Eks::Token { token },
        } = cli.command
        else {
            panic!("the plugin args must select eks token");
        };

        let target = token.target;
        assert_eq!(
            target.assume_input.account.as_ref().map(AccountId::as_str),
            Some("011111111111")
        );
        assert_eq!(
            target.assume_input.role.as_ref().map(Role::as_str),
            Some("Admin")
        );
        assert_eq!(target.region.as_str(), "eu-west-2");
        assert_eq!(
            target.cluster.as_ref().map(ClusterName::as_str),
            Some("np-london")
        );
        assert_eq!(
            target.session.sso.dirs.config_dir(),
            Some(std::path::absolute("/config").unwrap().as_path())
        );
        assert_eq!(
            target.session.sso.dirs.sso_cache_dir(),
            Some(std::path::absolute("/sso").unwrap().as_path())
        );
    }

    fn plugin_args(value: &Value) -> Vec<&str> {
        value["users"][0]["user"]["exec"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect()
    }

    #[test]
    fn the_kubeconfig_authenticates_through_aws_auth() {
        let sso_dirs = sso_dirs(None, None);
        assert_eq!(
            render_value(Some("apps"), &sso_dirs),
            json!({
                "apiVersion": "v1",
                "kind": "Config",
                "clusters": [{
                    "name": "np",
                    "cluster": {
                        "server": "https://example.eks.amazonaws.com",
                        "certificate-authority-data": "Q0E="
                    }
                }],
                "contexts": [{
                    "name": "np",
                    "context": { "cluster": "np", "user": "np", "namespace": "apps" }
                }],
                "users": [{
                    "name": "np",
                    "user": {
                        "exec": {
                            "apiVersion": "client.authentication.k8s.io/v1beta1",
                            "command": "aws-auth",
                            "args": [
                                "eks", "token",
                                "--account", "011111111111",
                                "--role", "Admin",
                                "--region", "eu-west-2",
                                "--cluster", "np-london"
                            ],
                            "interactiveMode": "IfAvailable",
                            "provideClusterInfo": false
                        }
                    }
                }],
                "current-context": "np"
            })
        );
    }

    #[test]
    fn no_namespace_leaves_the_key_out() {
        let sso_dirs = sso_dirs(None, None);
        let value = render_value(None, &sso_dirs);
        assert_eq!(
            value["contexts"][0]["context"],
            json!({ "cluster": "np", "user": "np" })
        );
    }

    #[test]
    fn a_custom_config_dir_is_passed_to_the_plugin() {
        let sso_dirs = sso_dirs(Some("/tmp/scratch"), None);
        let value = render_value(None, &sso_dirs);
        let config_dir = std::path::absolute("/tmp/scratch").unwrap();
        assert_eq!(
            plugin_args(&value)[10..],
            ["--config-dir", config_dir.to_str().unwrap()]
        );
    }

    #[test]
    fn a_relative_dir_is_made_absolute() {
        let sso_dirs = sso_dirs(Some("scratch"), Some("sso"));
        let value = render_value(None, &sso_dirs);
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            plugin_args(&value)[10..],
            [
                "--config-dir",
                cwd.join("scratch").to_str().unwrap(),
                "--sso-cache-dir",
                cwd.join("sso").to_str().unwrap(),
            ]
        );
    }
}
