use super::cache::{CacheManager, CacheManagerInputs};
use super::context_manager::Cluster;
use super::{Error, sign};
use aws_config::Region;
use aws_sdk_ssooidc::config::Credentials;
use jiff::SignedDuration;
use std::path::Path;

pub struct TokenInputs<'a> {
    pub cluster: &'a Cluster,
    pub eks_cache_dir: &'a Path,
    pub expiry: Option<SignedDuration>,
}

pub fn exec_token<F>(credential_resolver: F, inputs: TokenInputs<'_>) -> Result<(), Error>
where
    F: FnOnce() -> Result<Credentials, Error>,
{
    let region = Region::new(inputs.cluster.region.clone());
    let cache_manager = CacheManager::new(&CacheManagerInputs {
        account_id: &inputs.cluster.account,
        role: &inputs.cluster.role,
        cluster: &inputs.cluster.name,
        region: &region,
        cache_dir: inputs.eks_cache_dir,
    });

    let token = if let Some(hit) = cache_manager.resolve_cache_hit() {
        hit
    } else {
        let credentials = credential_resolver()?;

        let exec_credential = sign::generate_eks_token(
            &credentials,
            &region,
            &inputs.cluster.name,
            inputs.expiry.as_ref(),
        )?;

        let token = serde_json::to_string(&exec_credential).map_err(Error::Serde)?;
        cache_manager.cache_token(&token).map_err(Error::Cache)?;
        token
    };

    println!("{token}");

    Ok(())
}
