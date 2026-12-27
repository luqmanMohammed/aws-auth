use crate::cmd::AssumeTarget;
use crate::commands::alias::providers::{AliasEntry, ProvideAliases};
use crate::common::{Alias, AssumeIdentifier, Region};

#[derive(Debug)]
pub enum ResolveError<'a, PE: std::error::Error> {
    Provider(PE),
    AliasNotFound(&'a Alias),
    RegionMissing,
    /// An alias saved before aliases had to have a region.
    AliasWithoutRegion(&'a Alias, &'a AliasEntry),
}

impl<PE: std::error::Error> std::fmt::Display for ResolveError<'_, PE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::Provider(err) => write!(f, "Error from assume provider: {err}"),
            ResolveError::AliasNotFound(alias) => write!(f, "Alias {alias} not found"),
            ResolveError::RegionMissing => write!(f, "No region given, pass --region"),
            ResolveError::AliasWithoutRegion(alias, AliasEntry { account, role, .. }) => write!(
                f,
                "Alias {alias} has no region, pass --region or save one with \
                 aws-auth alias set {alias} --account {account} --role {role} \
                 --region <REGION> --overwrite"
            ),
        }
    }
}

impl<PE: std::error::Error> std::error::Error for ResolveError<'_, PE> {}

/// The region is the one given on the command line, else the alias's. There is no
/// default, so a command never runs in a region nobody chose.
pub fn resolve_assume_identifier<'c, 'p: 'c, A: ProvideAliases>(
    provider: &'p mut A,
    target: &'c AssumeTarget,
    region: Option<&'c Region>,
) -> Result<AssumeIdentifier<'c>, ResolveError<'c, A::Error>> {
    match target {
        AssumeTarget::Direct { account, role } => Ok(AssumeIdentifier {
            account,
            role,
            region: region.ok_or(ResolveError::RegionMissing)?,
        }),
        AssumeTarget::Alias(alias) => {
            provider.load_aliases().map_err(ResolveError::Provider)?;
            let entry = provider
                .get_alias(alias)
                .map_err(ResolveError::Provider)?
                .ok_or(ResolveError::AliasNotFound(alias))?;
            Ok(AssumeIdentifier {
                account: &entry.account,
                role: &entry.role,
                region: region
                    .or(entry.region.as_ref())
                    .ok_or(ResolveError::AliasWithoutRegion(alias, entry))?,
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
