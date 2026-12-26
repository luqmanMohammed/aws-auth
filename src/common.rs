use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub struct AssumeIdentifier<'a> {
    pub account: &'a AccountId,
    pub role: &'a Role,
    pub region: Region,
}

/// A string that is only built through its `FromStr`, so whatever that checks holds for every
/// value, including those read back through serde.
macro_rules! checked_string {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        impl PartialEq<&str> for $name {
            fn eq(&self, other: &&str) -> bool {
                self.0 == *other
            }
        }
    };
}

checked_string!(
    /// Twelve digits, the only shape an AWS account ID takes.
    AccountId
);

impl FromStr for AccountId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 12 {
            return Err(format!(
                "AWS Account ID must be exactly 12 digits, got {}",
                s.len()
            ));
        }
        if !s.chars().all(|c| c.is_ascii_digit()) {
            return Err("AWS Account ID must contain only digits".to_string());
        }
        Ok(Self(s.to_string()))
    }
}

checked_string!(
    /// AWS's own partition patterns list the known prefixes, so they would reject a region
    /// launched after them; this checks only the shape every region shares, such as eu-west-2 or
    /// us-gov-west-1.
    Region
);

impl FromStr for Region {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts: Vec<&str> = s.split('-').collect();
        let number = parts.pop().unwrap_or_default();
        let words_valid = parts.len() >= 2
            && parts
                .iter()
                .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()));
        let number_valid = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        if words_valid && number_valid {
            Ok(Self(s.to_string()))
        } else {
            Err("expected a region such as eu-west-2 or us-gov-west-1".to_string())
        }
    }
}

impl Default for Region {
    fn default() -> Self {
        Self("eu-west-2".to_string())
    }
}

impl Region {
    pub fn to_sdk(&self) -> aws_config::Region {
        aws_config::Region::new(self.0.clone())
    }
}

checked_string!(
    /// An IAM role name as SSO knows it.
    Role
);

impl FromStr for Role {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

checked_string!(
    /// A user-chosen name for an account and role pair, and optionally a region.
    Alias
);

impl FromStr for Alias {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.to_string()))
    }
}

checked_string!(
    /// An EKS cluster name, which EKS limits to 1 to 100 letters, digits, '-' or '_', starting
    /// with a letter or digit. It also names a token cache file, so it never holds a separator.
    ClusterName
);

impl FromStr for ClusterName {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let starts_well = s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
        if s.len() > 100 || !starts_well || !s.chars().all(allowed) {
            return Err(
                "expected 1 to 100 letters, digits, '-' or '_', starting with a letter or digit"
                    .to_string(),
            );
        }
        Ok(Self(s.to_string()))
    }
}

checked_string!(
    /// The IAM Identity Center start URL a sign-in begins at. Only the shape is checked, since
    /// AWS serves it from several hosts.
    StartUrl
);

impl FromStr for StartUrl {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let host = s
            .strip_prefix("https://")
            .map(|rest| rest.split('/').next().unwrap_or_default());
        let has_host = host.is_some_and(|host| !host.is_empty());
        if !has_host || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(
                "expected an https URL such as https://d-1234567890.awsapps.com/start".to_string(),
            );
        }
        Ok(Self(s.to_string()))
    }
}

// Tests were written by AI (Claude Opus 5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_digit_account_ids_are_accepted() {
        assert_eq!(
            "111111111111".parse::<AccountId>().unwrap().as_str(),
            "111111111111"
        );
        assert_eq!(
            "000000000000".parse::<AccountId>().unwrap().as_str(),
            "000000000000"
        );
    }

    #[test]
    fn the_wrong_length_is_rejected() {
        assert!("11111111111".parse::<AccountId>().is_err(), "eleven digits");
        assert!(
            "1111111111111".parse::<AccountId>().is_err(),
            "thirteen digits"
        );
        assert!("".parse::<AccountId>().is_err(), "empty");
    }

    #[test]
    fn non_digits_are_rejected() {
        assert!("11111111111a".parse::<AccountId>().is_err());
        assert!("1111 11111111".parse::<AccountId>().is_err());
        assert!("-11111111111".parse::<AccountId>().is_err());
    }

    #[test]
    fn regions_of_every_partition_are_accepted() {
        for region in [
            "eu-west-2",
            "ap-southeast-7",
            "mx-central-1",
            "cn-north-1",
            "us-gov-west-1",
            "us-iso-east-1",
            "us-isob-east-1",
            "eu-isoe-west-1",
            "us-isof-south-1",
            "eusc-de-east-1",
        ] {
            assert_eq!(region.parse::<Region>().unwrap().as_str(), region);
        }
    }

    #[test]
    fn malformed_regions_are_rejected() {
        for region in [
            "",
            "eu-west2",
            "euwest-2",
            "eu-west-",
            "eu--2",
            "-eu-west-2",
            "EU-WEST-2",
            "eu-west-2 ",
            "eu-west-2a",
            "x'; touch oops; '",
        ] {
            assert!(region.parse::<Region>().is_err(), "{region:?}");
        }
    }

    #[test]
    fn eks_cluster_names_are_accepted() {
        for name in [
            "prod",
            "np-london",
            "my_cluster-2",
            "0cluster",
            &"a".repeat(100),
        ] {
            assert_eq!(name.parse::<ClusterName>().unwrap().as_str(), name);
        }
    }

    #[test]
    fn malformed_cluster_names_are_rejected() {
        for name in [
            "",
            "-prod",
            "_prod",
            "pro d",
            "../prod",
            "prod/x",
            "prod.x",
            &"a".repeat(101),
        ] {
            assert!(name.parse::<ClusterName>().is_err(), "{name:?}");
        }
    }

    #[test]
    fn https_start_urls_are_accepted() {
        for url in [
            "https://d-1234567890.awsapps.com/start",
            "https://my-org.awsapps.com/start/",
            "https://start.us-gov-home.awsapps.com/directory/d-1234567890",
        ] {
            assert_eq!(url.parse::<StartUrl>().unwrap().as_str(), url);
        }
    }

    #[test]
    fn malformed_start_urls_are_rejected() {
        for url in [
            "",
            "d-1234567890.awsapps.com/start",
            "http://d-1234567890.awsapps.com/start",
            "https://",
            "https:///start",
            "https://d-1234567890.awsapps.com/start ",
        ] {
            assert!(url.parse::<StartUrl>().is_err(), "{url:?}");
        }
    }
}
