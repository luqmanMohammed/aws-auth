use super::context_files::ContextFiles;
use super::names::{ContextName, Namespace};
use super::{Error, describe_endpoint};
use crate::aws::eks::EksApi;
use crate::common::{AccountId, ClusterName, Region, Role};
use crate::utils::private_fs;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const CONTEXTS_FILE: &str = "eks-contexts.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cluster {
    #[serde(rename = "accountId")]
    pub account: AccountId,
    pub role: Role,
    pub region: Region,
    #[serde(rename = "cluster")]
    pub name: ClusterName,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterEndpoint {
    #[serde(rename = "endpoint")]
    pub url: String,
    pub certificate_authority_data: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedContext {
    #[serde(flatten)]
    pub cluster: Cluster,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<Namespace>,
    #[serde(
        rename = "ssoCacheDir",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub sso_cache_dir: Option<PathBuf>,
    /// The aws-auth that set or last refreshed the context, which its kubeconfigs run for tokens.
    pub binary: PathBuf,
    #[serde(flatten)]
    pub endpoint: ClusterEndpoint,
}

struct ContextStore {
    file_path: PathBuf,
    contexts: BTreeMap<ContextName, SavedContext>,
}

impl ContextStore {
    fn load(config_dir: &Path) -> io::Result<Self> {
        let file_path = config_dir.join(CONTEXTS_FILE);
        let contexts = match fs::read(&file_path) {
            Ok(contents) => serde_json::from_slice(&contents)?,
            Err(err) if err.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(err) => return Err(err),
        };
        Ok(Self {
            file_path,
            contexts,
        })
    }

    fn get(&self, name: &ContextName) -> Option<&SavedContext> {
        self.contexts.get(name)
    }

    fn require(&self, name: &ContextName) -> Result<&SavedContext, Error> {
        self.get(name)
            .ok_or_else(|| Error::ContextNotFound(name.to_string()))
    }

    fn into_context(mut self, name: &ContextName) -> Result<SavedContext, Error> {
        self.contexts
            .remove(name)
            .ok_or_else(|| Error::ContextNotFound(name.to_string()))
    }

    fn iter(&self) -> impl Iterator<Item = (&ContextName, &SavedContext)> {
        self.contexts.iter()
    }

    fn set(&mut self, name: &ContextName, context: SavedContext) -> io::Result<()> {
        self.contexts.insert(name.clone(), context);
        self.save()
    }

    fn unset(&mut self, name: &ContextName) -> io::Result<()> {
        self.contexts.remove(name);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        private_fs::write_atomic(&self.file_path, &serde_json::to_vec(&self.contexts)?)
    }
}

/// The saved contexts and their kubeconfig files, kept in step: every change to a context goes
/// through here and updates both. Each call reads the store afresh, so a write made after network
/// calls lands on what other runs saved meanwhile instead of on an earlier snapshot.
pub struct ContextManager<'a> {
    config_dir: &'a Path,
}

impl<'a> ContextManager<'a> {
    pub fn new(config_dir: &'a Path) -> Self {
        Self { config_dir }
    }

    fn load(&self) -> Result<ContextStore, Error> {
        ContextStore::load(self.config_dir).map_err(Error::ContextStore)
    }

    fn save(
        &self,
        store: &mut ContextStore,
        name: &ContextName,
        saved: &SavedContext,
    ) -> Result<(), Error> {
        store
            .set(name, saved.clone())
            .map_err(Error::ContextStore)?;
        ContextFiles::new(self.config_dir, name)
            .rewrite_all(saved)
            .map_err(Error::KubeconfigFile)
    }

    pub fn list(&self) -> Result<Vec<(ContextName, SavedContext)>, Error> {
        Ok(self.load()?.contexts.into_iter().collect())
    }

    pub fn get(&self, name: &ContextName) -> Result<SavedContext, Error> {
        self.load()?.into_context(name)
    }

    pub fn exists(&self, name: &ContextName) -> Result<bool, Error> {
        Ok(self.load()?.get(name).is_some())
    }

    pub fn set(
        &self,
        name: &ContextName,
        saved: &SavedContext,
        overwrite: bool,
    ) -> Result<(), Error> {
        let mut store = self.load()?;
        if !overwrite && store.get(name).is_some() {
            return Err(Error::ContextAlreadyExists(name.to_string()));
        }
        self.save(&mut store, name, saved)
    }

    pub fn unset(&self, name: &ContextName) -> Result<(), Error> {
        self.load()?.unset(name).map_err(Error::ContextStore)?;
        ContextFiles::new(self.config_dir, name)
            .remove()
            .map_err(Error::KubeconfigFile)
    }

    pub fn kubeconfig(
        &self,
        name: &ContextName,
        namespace: Option<&Namespace>,
    ) -> Result<PathBuf, Error> {
        let store = self.load()?;
        ContextFiles::new(self.config_dir, name)
            .write_for_namespace(store.require(name)?, namespace)
            .map_err(Error::KubeconfigFile)
    }

    pub fn refresh<A, F>(
        &self,
        names: &[ContextName],
        binary: &Path,
        mut eks_client: F,
    ) -> Result<(), Error>
    where
        A: EksApi,
        F: FnMut(&Cluster) -> Result<A, Error>,
    {
        let snapshot = self.load()?;
        let names: Vec<ContextName> = if names.is_empty() {
            snapshot.iter().map(|(name, _)| name.clone()).collect()
        } else {
            names.to_vec()
        };

        let mut failed = Vec::new();
        for name in names {
            if let Err(err) = self.refresh_one(&snapshot, &name, binary, &mut eks_client) {
                eprintln!("aws-auth: {name}: {err}");
                failed.push(name.to_string());
            }
        }

        if failed.is_empty() {
            Ok(())
        } else {
            Err(Error::RefreshFailed(failed.join(", ")))
        }
    }

    fn refresh_one<A, F>(
        &self,
        snapshot: &ContextStore,
        name: &ContextName,
        binary: &Path,
        eks_client: &mut F,
    ) -> Result<(), Error>
    where
        A: EksApi,
        F: FnMut(&Cluster) -> Result<A, Error>,
    {
        let described = &snapshot.require(name)?.cluster;
        let endpoint = describe_endpoint(&eks_client(described)?, &described.name)?;

        let mut store = self.load()?;
        let mut saved = store.require(name)?.clone();
        if saved.cluster != *described {
            return Ok(());
        }
        saved.endpoint = endpoint;
        saved.binary = binary.to_path_buf();
        self.save(&mut store, name, &saved)
    }
}

// Tests were written by AI (Claude Opus 5.5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;
    use crate::aws::ApiResult;
    use crate::utils::test_support::TempDir;
    use aws_sdk_eks::operation::describe_cluster::{
        DescribeClusterError, DescribeClusterInput, DescribeClusterOutput,
    };
    use aws_sdk_eks::types::{Certificate, Cluster as EksCluster};
    use aws_smithy_runtime_api::client::result::SdkError;

    struct FakeEks {
        endpoint: Option<&'static str>,
    }

    impl EksApi for FakeEks {
        fn describe_cluster(
            &self,
            input: DescribeClusterInput,
        ) -> ApiResult<DescribeClusterOutput, DescribeClusterError> {
            let Some(endpoint) = self.endpoint else {
                return Err(Box::new(SdkError::construction_failure("unreachable")));
            };
            let cluster = EksCluster::builder()
                .name(input.name.unwrap_or_default())
                .endpoint(endpoint)
                .certificate_authority(Certificate::builder().data("new-ca").build())
                .build();
            Ok(DescribeClusterOutput::builder().cluster(cluster).build())
        }
    }

    fn saved(cluster: &str, namespace: Option<&str>) -> SavedContext {
        SavedContext {
            cluster: Cluster {
                account: "111111111111".parse().unwrap(),
                role: "Admin".parse().unwrap(),
                region: "eu-west-2".parse().unwrap(),
                name: cluster.parse().unwrap(),
            },
            namespace: namespace.map(|ns| ns.parse().unwrap()),
            sso_cache_dir: None,
            binary: PathBuf::from("/old/aws-auth"),
            endpoint: ClusterEndpoint {
                url: "https://old".to_string(),
                certificate_authority_data: "old-ca".to_string(),
            },
        }
    }

    fn ctx(name: &str) -> ContextName {
        name.parse().unwrap()
    }

    fn refresh_all(
        dir: &Path,
        names: &[ContextName],
        endpoint: fn(&Cluster) -> Option<&'static str>,
    ) -> Result<(), Error> {
        ContextManager::new(dir).refresh(names, Path::new("/new/aws-auth"), |cluster| {
            Ok(FakeEks {
                endpoint: endpoint(cluster),
            })
        })
    }

    #[test]
    fn a_missing_file_is_an_empty_store() {
        let dir = TempDir::new("eks-ctx-empty");
        let store = ContextStore::load(dir.path()).unwrap();
        assert_eq!(store.iter().count(), 0);
    }

    #[test]
    fn contexts_survive_a_reload() {
        let dir = TempDir::new("eks-ctx-roundtrip");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store
            .set(&ctx("np"), saved("np-london", Some("kube-system")))
            .unwrap();
        store.set(&ctx("prod"), saved("prod-london", None)).unwrap();

        let reloaded = ContextStore::load(dir.path()).unwrap();
        assert_eq!(
            reloaded.get(&ctx("np")),
            Some(&saved("np-london", Some("kube-system")))
        );
        assert_eq!(
            reloaded.get(&ctx("prod")),
            Some(&saved("prod-london", None))
        );
        assert_eq!(
            reloaded
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["np", "prod"],
            "contexts are listed in name order"
        );
    }

    #[test]
    fn a_store_naming_a_context_outside_its_directory_is_rejected() {
        let dir = TempDir::new("eks-ctx-bad-name");
        let mut contexts = serde_json::Map::new();
        contexts.insert(
            "../escape".to_string(),
            serde_json::to_value(saved("np-london", None)).unwrap(),
        );
        fs::write(
            dir.join(CONTEXTS_FILE),
            serde_json::to_vec(&contexts).unwrap(),
        )
        .unwrap();
        assert!(ContextStore::load(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_store_is_owner_only() {
        let dir = TempDir::new("eks-ctx-mode");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();
        assert_eq!(
            crate::utils::test_support::mode_of(&dir.join(CONTEXTS_FILE)),
            0o600
        );
    }

    #[test]
    fn unset_removes_only_the_named_context() {
        let dir = TempDir::new("eks-ctx-unset");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();
        store.set(&ctx("prod"), saved("prod-london", None)).unwrap();
        store.unset(&ctx("np")).unwrap();

        let reloaded = ContextStore::load(dir.path()).unwrap();
        assert!(reloaded.get(&ctx("np")).is_none());
        assert!(reloaded.get(&ctx("prod")).is_some());
    }

    #[test]
    fn an_absent_namespace_is_not_written() {
        let json = serde_json::to_string(&saved("np-london", None)).unwrap();
        assert!(!json.contains("namespace"), "{json}");
    }

    #[test]
    fn a_kubeconfig_is_only_written_for_a_saved_context() {
        let dir = TempDir::new("eks-ctx-path");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();

        let contexts = ContextManager::new(dir.path());
        let path = contexts.kubeconfig(&ctx("np"), None).unwrap();
        assert!(path.exists());
        assert!(matches!(
            contexts.kubeconfig(&ctx("nope"), None),
            Err(Error::ContextNotFound(_))
        ));
        assert!(!dir.join("eks/contexts/nope").exists());
    }

    #[test]
    fn refresh_replaces_only_the_endpoint_ca_and_binary() {
        let dir = TempDir::new("eks-ctx-refresh");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store
            .set(&ctx("np"), saved("np-london", Some("apps")))
            .unwrap();

        refresh_all(dir.path(), &[], |_| Some("https://new")).unwrap();

        let refreshed = ContextStore::load(dir.path()).unwrap();
        let context = refreshed.get(&ctx("np")).unwrap();
        assert_eq!(context.endpoint.url, "https://new");
        assert_eq!(context.endpoint.certificate_authority_data, "new-ca");
        assert_eq!(
            context.binary,
            Path::new("/new/aws-auth"),
            "the refreshing binary"
        );
        assert_eq!(context.cluster, saved("np-london", None).cluster);
        assert_eq!(
            context.namespace.as_ref().map(Namespace::as_str),
            Some("apps")
        );
    }

    #[test]
    fn refresh_rewrites_the_context_kubeconfig() {
        let dir = TempDir::new("eks-ctx-refresh-file");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();
        let path = ContextManager::new(dir.path())
            .kubeconfig(&ctx("np"), None)
            .unwrap();

        refresh_all(dir.path(), &[], |_| Some("https://new")).unwrap();

        assert!(fs::read_to_string(path).unwrap().contains("https://new"));
    }

    #[test]
    fn refresh_carries_on_past_a_failure_and_reports_it() {
        let dir = TempDir::new("eks-ctx-refresh-fail");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("broken"), saved("broken", None)).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();

        let err = refresh_all(dir.path(), &[], |cluster| {
            (cluster.name != "broken").then_some("https://new")
        })
        .unwrap_err();

        assert!(
            matches!(&err, Error::RefreshFailed(names) if names == "broken"),
            "{err}"
        );
        let refreshed = ContextStore::load(dir.path()).unwrap();
        assert_eq!(
            refreshed.get(&ctx("np")).unwrap().endpoint.url,
            "https://new"
        );
        assert_eq!(
            refreshed.get(&ctx("broken")).unwrap().endpoint.url,
            "https://old"
        );
    }

    fn refresh_during(
        dir: &TempDir,
        names: &[ContextName],
        meanwhile: impl Fn(&mut ContextStore),
    ) -> Result<(), Error> {
        ContextManager::new(dir.path()).refresh(names, Path::new("/new/aws-auth"), |_| {
            meanwhile(&mut ContextStore::load(dir.path()).unwrap());
            Ok(FakeEks {
                endpoint: Some("https://new"),
            })
        })
    }

    #[test]
    fn a_context_unset_during_a_refresh_stays_unset() {
        let dir = TempDir::new("eks-ctx-refresh-unset");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();

        let err = refresh_during(&dir, &[ctx("np")], |store| {
            store.unset(&ctx("np")).unwrap();
        })
        .unwrap_err();

        assert!(matches!(&err, Error::RefreshFailed(names) if names == "np"));
        assert!(
            ContextStore::load(dir.path())
                .unwrap()
                .get(&ctx("np"))
                .is_none()
        );
        assert!(!dir.join("eks/contexts/np").exists());
    }

    #[test]
    fn a_context_set_during_a_refresh_is_kept() {
        let dir = TempDir::new("eks-ctx-refresh-set");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();

        refresh_during(&dir, &[ctx("np")], |store| {
            store.set(&ctx("prod"), saved("prod-london", None)).unwrap();
        })
        .unwrap();

        let reloaded = ContextStore::load(dir.path()).unwrap();
        assert_eq!(
            reloaded.get(&ctx("np")).unwrap().endpoint.url,
            "https://new"
        );
        assert_eq!(
            reloaded.get(&ctx("prod")),
            Some(&saved("prod-london", None))
        );
    }

    #[test]
    fn a_context_repointed_during_a_refresh_keeps_its_new_cluster() {
        let dir = TempDir::new("eks-ctx-refresh-repoint");
        let mut store = ContextStore::load(dir.path()).unwrap();
        store.set(&ctx("np"), saved("np-london", None)).unwrap();

        refresh_during(&dir, &[ctx("np")], |store| {
            store
                .set(&ctx("np"), saved("np-paris", Some("apps")))
                .unwrap();
        })
        .unwrap();

        assert_eq!(
            ContextStore::load(dir.path()).unwrap().get(&ctx("np")),
            Some(&saved("np-paris", Some("apps")))
        );
    }

    #[test]
    fn set_refuses_an_existing_context_without_overwrite() {
        let dir = TempDir::new("eks-ctx-set");
        let contexts = ContextManager::new(dir.path());
        contexts
            .set(&ctx("np"), &saved("np-london", None), false)
            .unwrap();

        assert!(matches!(
            contexts.set(&ctx("np"), &saved("np-paris", None), false),
            Err(Error::ContextAlreadyExists(_))
        ));
        assert!(contexts.exists(&ctx("np")).unwrap());
        contexts
            .set(&ctx("np"), &saved("np-paris", None), true)
            .unwrap();
        assert_eq!(contexts.get(&ctx("np")).unwrap(), saved("np-paris", None));
    }

    #[test]
    fn unset_removes_the_context_and_its_files() {
        let dir = TempDir::new("eks-ctx-manager-unset");
        let contexts = ContextManager::new(dir.path());
        contexts
            .set(&ctx("np"), &saved("np-london", None), false)
            .unwrap();
        contexts.kubeconfig(&ctx("np"), None).unwrap();

        contexts.unset(&ctx("np")).unwrap();

        assert!(contexts.list().unwrap().is_empty());
        assert!(!dir.join("eks/contexts/np").exists());
    }

    #[test]
    fn refreshing_an_unknown_context_fails() {
        let dir = TempDir::new("eks-ctx-refresh-unknown");
        let err = refresh_all(dir.path(), &[ctx("nope")], |_| Some("https://new")).unwrap_err();
        assert!(matches!(err, Error::RefreshFailed(_)));
    }
}
