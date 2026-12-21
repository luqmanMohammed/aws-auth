use super::context_manager::SavedContext;
use super::kubeconfig::{self, KubeconfigInputs, SsoDirs};
use super::names::{ContextName, Namespace};
use super::{CONTEXTS_DIR, EKS_DIR};
use crate::utils::private_fs;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DEFAULT_FILE: &str = "kubeconfig.json";
const NAMESPACE_FILE_PREFIX: &str = "kubeconfig-";
const FILE_SUFFIX: &str = ".json";

#[cfg(unix)]
fn make_read_only(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o400))
}

#[cfg(not(unix))]
fn make_read_only(path: &Path) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions)
}

/// Unix replaces and deletes a read-only file through its directory, so there is nothing to do.
#[cfg(unix)]
fn make_writable(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Windows refuses to replace or delete a read-only file, so aws-auth lifts the flag for its own
/// writes and puts it back after.
#[cfg(not(unix))]
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "not unix: clears the read-only attribute, there are no mode bits to open up"
)]
fn make_writable(path: &Path) -> io::Result<()> {
    let mut permissions = match fs::metadata(path) {
        Ok(metadata) => metadata.permissions(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}

/// The namespace whose own file serves `requested`: none for the saved namespace, which the
/// default file already carries, so asking for it by name never makes a second file.
fn file_namespace<'n>(
    saved: &SavedContext,
    requested: Option<&'n Namespace>,
) -> Option<&'n Namespace> {
    requested.filter(|namespace| saved.namespace.as_ref() != Some(*namespace))
}

/// A context's kubeconfigs: one with its saved namespace, plus one for each other namespace
/// asked for. They live exactly as long as the context.
pub struct ContextFiles<'a> {
    config_dir: &'a Path,
    dir: PathBuf,
    name: &'a ContextName,
}

impl<'a> ContextFiles<'a> {
    pub fn new(config_dir: &'a Path, name: &'a ContextName) -> Self {
        Self {
            config_dir,
            dir: config_dir
                .join(EKS_DIR)
                .join(CONTEXTS_DIR)
                .join(name.as_str()),
            name,
        }
    }

    fn path(&self, file_namespace: Option<&Namespace>) -> PathBuf {
        match file_namespace {
            None => self.dir.join(DEFAULT_FILE),
            Some(namespace) => self
                .dir
                .join(format!("{NAMESPACE_FILE_PREFIX}{namespace}{FILE_SUFFIX}")),
        }
    }

    fn write_file(
        &self,
        saved: &SavedContext,
        file_namespace: Option<&Namespace>,
    ) -> io::Result<PathBuf> {
        let sso_dirs = SsoDirs::new(Some(self.config_dir), saved.sso_cache_dir.as_deref())?;
        let command = saved.binary.to_string_lossy();
        let kubeconfig = kubeconfig::render(&KubeconfigInputs {
            kubeconfig_name: self.name.as_str(),
            cluster: &saved.cluster,
            endpoint: &saved.endpoint,
            namespace: file_namespace
                .or(saved.namespace.as_ref())
                .map(Namespace::as_str),
            command: &command,
            sso_dirs: &sso_dirs,
        });
        let path = self.path(file_namespace);
        if fs::read(&path).is_ok_and(|existing| existing == kubeconfig.as_bytes()) {
            return Ok(path);
        }
        private_fs::create_dir_all(&self.dir)?;
        make_writable(&path)?;
        private_fs::write_atomic(&path, kubeconfig.as_bytes())?;
        make_read_only(&path)?;
        Ok(path)
    }

    pub fn write_for_namespace(
        &self,
        saved: &SavedContext,
        namespace: Option<&Namespace>,
    ) -> io::Result<PathBuf> {
        self.write_file(saved, file_namespace(saved, namespace))
    }

    pub fn rewrite_all(&self, saved: &SavedContext) -> io::Result<()> {
        self.write_file(saved, None)?;
        for namespace in self.namespaces()? {
            self.write_file(saved, Some(&namespace))?;
        }
        Ok(())
    }

    fn namespaces(&self) -> io::Result<Vec<Namespace>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(err),
        };
        Ok(entries
            .flatten()
            .filter_map(|entry| {
                entry
                    .file_name()
                    .to_str()?
                    .strip_prefix(NAMESPACE_FILE_PREFIX)?
                    .strip_suffix(FILE_SUFFIX)?
                    .parse()
                    .ok()
            })
            .collect())
    }

    pub fn remove(&self) -> io::Result<()> {
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                make_writable(&entry.path())?;
            }
        }
        match fs::remove_dir_all(&self.dir) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

// Tests were written by AI (Claude Opus 5.5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::eks::context_manager::{Cluster, ClusterEndpoint};
    use crate::utils::test_support::TempDir;

    fn saved(namespace: Option<&str>, endpoint: &str) -> SavedContext {
        SavedContext {
            cluster: Cluster {
                account: "111111111111".parse().unwrap(),
                role: "Admin".parse().unwrap(),
                region: "eu-west-2".parse().unwrap(),
                name: "np-london".parse().unwrap(),
            },
            namespace: namespace.map(|ns| ns.parse().unwrap()),
            sso_cache_dir: None,
            binary: PathBuf::from("/usr/local/bin/aws-auth"),
            endpoint: ClusterEndpoint {
                url: endpoint.to_string(),
                certificate_authority_data: "Q0E=".to_string(),
            },
        }
    }

    fn name() -> ContextName {
        "np".parse().unwrap()
    }

    fn namespace(ns: &str) -> Namespace {
        ns.parse().unwrap()
    }

    fn file_namespace(path: &Path) -> Option<String> {
        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        value["contexts"][0]["context"]["namespace"]
            .as_str()
            .map(str::to_string)
    }

    #[test]
    fn the_saved_namespace_uses_the_context_file() {
        let dir = TempDir::new("eks-files-default");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let saved = saved(Some("apps"), "https://a");

        let default = files.write_for_namespace(&saved, None).unwrap();
        let same = files
            .write_for_namespace(&saved, Some(&namespace("apps")))
            .unwrap();

        assert_eq!(default, dir.join("eks/contexts/np/kubeconfig.json"));
        assert_eq!(
            same, default,
            "asking for the saved namespace is the same file"
        );
        assert_eq!(file_namespace(&default).as_deref(), Some("apps"));
    }

    #[test]
    fn another_namespace_gets_a_file_beside_it() {
        let dir = TempDir::new("eks-files-variant");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let saved = saved(Some("apps"), "https://a");

        let system = files
            .write_for_namespace(&saved, Some(&namespace("kube-system")))
            .unwrap();

        assert_eq!(
            system,
            dir.join("eks/contexts/np/kubeconfig-kube-system.json")
        );
        assert_eq!(file_namespace(&system).as_deref(), Some("kube-system"));
    }

    #[cfg(unix)]
    #[test]
    fn the_files_are_read_only() {
        let dir = TempDir::new("eks-files-mode");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let path = files
            .write_for_namespace(&saved(None, "https://a"), None)
            .unwrap();
        assert_eq!(crate::utils::test_support::mode_of(&path), 0o400);
    }

    #[test]
    fn rewriting_updates_every_file_already_written() {
        let dir = TempDir::new("eks-files-rewrite");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let old = saved(Some("apps"), "https://old");
        let default = files.write_for_namespace(&old, None).unwrap();
        let system = files
            .write_for_namespace(&old, Some(&namespace("kube-system")))
            .unwrap();

        files
            .rewrite_all(&saved(Some("apps"), "https://new"))
            .unwrap();

        for path in [&default, &system] {
            assert!(
                fs::read_to_string(path).unwrap().contains("https://new"),
                "{path:?}"
            );
        }
        assert_eq!(file_namespace(&system).as_deref(), Some("kube-system"));
    }

    #[test]
    fn a_namespace_file_survives_the_saved_namespace_changing_to_it() {
        let dir = TempDir::new("eks-files-renamespace");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let system = files
            .write_for_namespace(&saved(None, "https://a"), Some(&namespace("kube-system")))
            .unwrap();

        files
            .rewrite_all(&saved(Some("kube-system"), "https://b"))
            .unwrap();

        assert!(fs::read_to_string(&system).unwrap().contains("https://b"));
    }

    #[test]
    fn the_files_sign_in_through_the_context_binary_and_dirs() {
        let dir = TempDir::new("eks-files-dirs");
        let name = name();
        let files = ContextFiles::new(dir.path(), &name);
        let with_cache = SavedContext {
            sso_cache_dir: Some(PathBuf::from("/sso")),
            ..saved(None, "https://a")
        };

        let path = files.write_for_namespace(&with_cache, None).unwrap();

        let value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(
            value["users"][0]["user"]["exec"]["command"],
            "/usr/local/bin/aws-auth"
        );
        let args: Vec<&str> = value["users"][0]["user"]["exec"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|arg| arg.as_str().unwrap())
            .collect();
        let config_dir = std::path::absolute(dir.path()).unwrap();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--config-dir", config_dir.to_str().unwrap()]),
            "{args:?}"
        );
        let sso_cache_dir = std::path::absolute("/sso").unwrap();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--sso-cache-dir", sso_cache_dir.to_str().unwrap()]),
            "{args:?}"
        );
    }

    #[test]
    fn removing_deletes_every_file_of_the_context_only() {
        let dir = TempDir::new("eks-files-remove");
        let np = name();
        let prod: ContextName = "prod".parse().unwrap();
        let np_files = ContextFiles::new(dir.path(), &np);
        let prod_files = ContextFiles::new(dir.path(), &prod);
        np_files
            .write_for_namespace(&saved(None, "https://a"), Some(&namespace("apps")))
            .unwrap();
        let prod_path = prod_files
            .write_for_namespace(&saved(None, "https://a"), None)
            .unwrap();

        np_files.remove().unwrap();
        np_files.remove().unwrap();

        assert!(!dir.join("eks/contexts/np").exists());
        assert!(prod_path.exists());
    }
}
