use crate::cmd::AssumeTarget;
use crate::commands::alias::providers::ProvideAliases;
use crate::common::{Alias, AssumeIdentifier, Region};

#[derive(Debug)]
pub enum ResolveError<'a, PE: std::error::Error> {
    Provider(PE),
    AliasNotFound(&'a Alias),
}

impl<PE: std::error::Error> std::fmt::Display for ResolveError<'_, PE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::Provider(err) => write!(f, "Error from assume provider: {err}"),
            ResolveError::AliasNotFound(alias) => write!(f, "Alias {alias} not found"),
        }
    }
}

impl<PE: std::error::Error> std::error::Error for ResolveError<'_, PE> {}

/// The region is the one given on the command line, else the alias's, else the default.
pub fn resolve_assume_identifier<'c, 'p: 'c, A: ProvideAliases>(
    provider: &'p mut A,
    target: &'c AssumeTarget,
    region: Option<&Region>,
) -> Result<AssumeIdentifier<'c>, ResolveError<'c, A::Error>> {
    match target {
        AssumeTarget::Direct { account, role } => Ok(AssumeIdentifier {
            account,
            role,
            region: region.cloned().unwrap_or_default(),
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
                    .cloned()
                    .unwrap_or_default(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::alias::providers::json_alias_provider::JsonAliasProvider;
    use tempfile::TempDir;

    fn region_for(target: &AssumeTarget, flag: Option<&str>) -> String {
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
            .unwrap()
            .region
            .to_string()
    }

    fn alias(name: &str) -> AssumeTarget {
        AssumeTarget::Alias(name.parse().unwrap())
    }

    #[test]
    fn the_region_flag_wins_over_the_alias_region() {
        assert_eq!(region_for(&alias("us"), Some("ap-south-1")), "ap-south-1");
    }

    #[test]
    fn the_alias_region_is_used_without_the_flag() {
        assert_eq!(region_for(&alias("us"), None), "us-east-1");
    }

    #[test]
    fn the_default_region_is_used_when_nothing_names_one() {
        let direct = AssumeTarget::Direct {
            account: "111111111111".parse().unwrap(),
            role: "Admin".parse().unwrap(),
        };
        assert_eq!(region_for(&alias("old"), None), "eu-west-2");
        assert_eq!(region_for(&direct, None), "eu-west-2");
    }
}
