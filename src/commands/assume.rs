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
    /// An alias saved before aliases had to have a region.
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

/// The region is the one given on the command line, else the alias's. There is no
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
            region: region.cloned().ok_or(ResolveError::RegionMissing)?,
        }),
        AssumeTarget::Alias(alias) => {
            provider.load_aliases().map_err(ResolveError::Provider)?;
            let entry = provider
                .get_alias(alias)
                .map_err(ResolveError::Provider)?
                .ok_or_else(|| ResolveError::AliasNotFound(alias.clone()))?;
            let region = region.or(entry.region.as_ref()).cloned().ok_or_else(|| {
                ResolveError::AliasWithoutRegion {
                    alias: alias.clone(),
                    account: entry.account.clone(),
                    role: entry.role.clone(),
                }
            })?;
            Ok(AssumeIdentifier {
                account: entry.account.clone(),
                role: entry.role.clone(),
                region,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::alias::providers::json_alias_provider::JsonAliasProvider;
    use tempfile::TempDir;

    fn region_for(target: &AssumeTarget, flag: Option<&str>) -> Result<String, String> {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("aliases.json");
        // "old" is as written before aliases could hold a region.
        std::fs::write(
            &path,
            r#"{
                "old": {"accountId": "111111111111", "role": "Admin"},
                "us": {"accountId": "111111111111", "role": "Admin", "region": "us-east-1"}
            }"#,
        )
        .unwrap();
        let flag: Option<Region> = flag.map(|region| region.parse().unwrap());
        let mut provider = JsonAliasProvider::new(path);
        resolve_assume_identifier(&mut provider, target, flag.as_ref())
            .map(|identity| identity.region.to_string())
            .map_err(|err| err.to_string())
    }

    fn alias(name: &str) -> AssumeTarget {
        AssumeTarget::Alias(name.parse().unwrap())
    }

    #[test]
    fn the_region_flag_wins_over_the_alias_region() {
        assert_eq!(
            region_for(&alias("us"), Some("ap-south-1")).unwrap(),
            "ap-south-1"
        );
    }

    #[test]
    fn the_alias_region_is_used_without_the_flag() {
        assert_eq!(region_for(&alias("us"), None).unwrap(), "us-east-1");
    }

    #[test]
    fn an_account_and_role_need_the_region_flag() {
        let direct = AssumeTarget::Direct {
            account: "111111111111".parse().unwrap(),
            role: "Admin".parse().unwrap(),
        };
        assert_eq!(region_for(&direct, Some("us-east-1")).unwrap(), "us-east-1");
        assert_eq!(
            region_for(&direct, None).unwrap_err(),
            "No region given, pass --region"
        );
    }

    #[test]
    fn an_alias_without_a_region_needs_the_flag_and_says_how_to_save_one() {
        assert_eq!(
            region_for(&alias("old"), Some("us-east-1")).unwrap(),
            "us-east-1"
        );
        assert_eq!(
            region_for(&alias("old"), None).unwrap_err(),
            "Alias old has no region, pass --region or save one with aws-auth alias set old \
             --account 111111111111 --role Admin --region <REGION> --overwrite"
        );
    }
}
