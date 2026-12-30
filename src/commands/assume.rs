use crate::cmd::AssumeTarget;
use crate::commands::alias::providers::ProvideAliases;
use crate::common::{AccountId, Alias, AssumeIdentifier, Region, Role};

#[derive(Debug, thiserror::Error)]
pub enum ResolveError<PE: std::error::Error> {
    #[error("Error from assume provider: {0}")]
    Provider(PE),
    #[error("Alias {0} not found")]
    AliasNotFound(Alias),
    #[error("No region given, pass --region")]
    RegionMissing,
    #[error(
        "Alias {alias} has no region, pass --region or save one with \
         aws-auth alias set {alias} --account {account} --role {role} \
         --region <REGION> --overwrite"
    )]
    AliasWithoutRegion {
        alias: Alias,
        account: AccountId,
        role: Role,
    },
}

/// The region is the one given on the command line, else the alias's, else none: there is no
/// default, so a command never runs in a region nobody chose.
pub fn resolve_assume_identifier<A: ProvideAliases>(
    provider: &mut A,
    target: &AssumeTarget,
    region: Option<&Region>,
) -> Result<AssumeIdentifier, ResolveError<A::Error>> {
    match target {
        AssumeTarget::Direct { account, role } => Ok(AssumeIdentifier {
            account: account.clone(),
            role: role.clone(),
            region: region.cloned(),
        }),
        AssumeTarget::Alias(alias) => {
            provider.load_aliases().map_err(ResolveError::Provider)?;
            let entry = provider
                .get_alias(alias)
                .map_err(ResolveError::Provider)?
                .ok_or_else(|| ResolveError::AliasNotFound(alias.clone()))?;
            Ok(AssumeIdentifier {
                account: entry.account.clone(),
                role: entry.role.clone(),
                region: region.or(entry.region.as_ref()).cloned(),
            })
        }
    }
}

/// As [`resolve_assume_identifier`], for a command that cannot run without a region.
pub fn resolve_assume_identifier_in_region<A: ProvideAliases>(
    provider: &mut A,
    target: &AssumeTarget,
    region: Option<&Region>,
) -> Result<AssumeIdentifier<Region>, ResolveError<A::Error>> {
    let AssumeIdentifier {
        account,
        role,
        region,
    } = resolve_assume_identifier(provider, target, region)?;
    let region = match (region, target) {
        (Some(region), _) => region,
        (None, AssumeTarget::Direct { .. }) => return Err(ResolveError::RegionMissing),
        (None, AssumeTarget::Alias(alias)) => {
            return Err(ResolveError::AliasWithoutRegion {
                alias: alias.clone(),
                account,
                role,
            });
        }
    };
    Ok(AssumeIdentifier {
        account,
        role,
        region,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::alias::providers::json_alias_provider::JsonAliasProvider;
    use tempfile::TempDir;

    const ALIASES: &str = r#"{
        "bare": {"accountId": "111111111111", "role": "Admin"},
        "us": {"accountId": "111111111111", "role": "Admin", "region": "us-east-1"}
    }"#;

    fn provider() -> (TempDir, JsonAliasProvider) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("aliases.json");
        std::fs::write(&path, ALIASES).unwrap();
        (dir, JsonAliasProvider::new(path))
    }

    fn region_for(target: &AssumeTarget, flag: Option<&str>) -> Option<String> {
        let (_dir, mut provider) = provider();
        let flag: Option<Region> = flag.map(|region| region.parse().unwrap());
        resolve_assume_identifier(&mut provider, target, flag.as_ref())
            .unwrap()
            .region
            .map(|region| region.to_string())
    }

    fn required_region_for(target: &AssumeTarget, flag: Option<&str>) -> Result<String, String> {
        let (_dir, mut provider) = provider();
        let flag: Option<Region> = flag.map(|region| region.parse().unwrap());
        resolve_assume_identifier_in_region(&mut provider, target, flag.as_ref())
            .map(|identity| identity.region.to_string())
            .map_err(|err| err.to_string())
    }

    fn alias(name: &str) -> AssumeTarget {
        AssumeTarget::Alias(name.parse().unwrap())
    }

    fn direct() -> AssumeTarget {
        AssumeTarget::Direct {
            account: "111111111111".parse().unwrap(),
            role: "Admin".parse().unwrap(),
        }
    }

    #[test]
    fn the_region_flag_wins_over_the_alias_region() {
        assert_eq!(
            region_for(&alias("us"), Some("ap-south-1")).as_deref(),
            Some("ap-south-1")
        );
        assert_eq!(
            required_region_for(&alias("us"), Some("ap-south-1")).unwrap(),
            "ap-south-1"
        );
    }

    #[test]
    fn the_alias_region_is_used_without_the_flag() {
        assert_eq!(region_for(&alias("us"), None).as_deref(), Some("us-east-1"));
        assert_eq!(
            required_region_for(&alias("us"), None).unwrap(),
            "us-east-1"
        );
    }

    #[test]
    fn without_the_flag_or_an_alias_region_there_is_none() {
        assert_eq!(region_for(&direct(), None), None);
        assert_eq!(region_for(&alias("bare"), None), None);
        assert_eq!(
            region_for(&direct(), Some("us-east-1")).as_deref(),
            Some("us-east-1")
        );
        assert_eq!(
            region_for(&alias("bare"), Some("us-east-1")).as_deref(),
            Some("us-east-1")
        );
    }

    #[test]
    fn an_account_and_role_need_the_flag_where_a_region_is_required() {
        assert_eq!(
            required_region_for(&direct(), None).unwrap_err(),
            "No region given, pass --region"
        );
    }

    #[test]
    fn an_alias_without_a_region_says_how_to_save_one_where_a_region_is_required() {
        assert_eq!(
            required_region_for(&alias("bare"), None).unwrap_err(),
            "Alias bare has no region, pass --region or save one with aws-auth alias set bare \
             --account 111111111111 --role Admin --region <REGION> --overwrite"
        );
    }
}
