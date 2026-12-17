use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A context name names its kubeconfig directory, so it can never reach outside it. Lowercase
/// only, because a case-insensitive filesystem would give NP and np the same directory.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ContextName(String);

impl ContextName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ContextName {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let allowed =
            |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-');
        if s.is_empty() || s.starts_with('.') || !s.chars().all(allowed) {
            return Err(
                "must be lowercase letters, digits, '.', '_' or '-', and not start with '.'"
                    .to_string(),
            );
        }
        Ok(Self(s.to_string()))
    }
}

impl TryFrom<String> for ContextName {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<ContextName> for String {
    fn from(value: ContextName) -> Self {
        value.0
    }
}

impl fmt::Display for ContextName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A Kubernetes namespace name (an RFC 1123 label), which also names a kubeconfig file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Namespace(String);

impl Namespace {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Namespace {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let edge = |c: Option<char>| c.is_some_and(|c| c != '-');
        if s.len() > 63
            || !s.chars().all(allowed)
            || !edge(s.chars().next())
            || !edge(s.chars().last())
        {
            return Err(
                "must be at most 63 lowercase letters, digits or '-', starting and ending with a letter or digit"
                    .to_string(),
            );
        }
        Ok(Self(s.to_string()))
    }
}

impl TryFrom<String> for Namespace {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Namespace> for String {
    fn from(value: Namespace) -> Self {
        value.0
    }
}

impl fmt::Display for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

// Tests were written by AI (Claude Opus 5.5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_names_stay_inside_their_directory() {
        for valid in ["np", "prod-london", "cp.prod_seoul", "a1"] {
            assert!(valid.parse::<ContextName>().is_ok(), "{valid}");
        }
        for invalid in [
            "", ".", "..", ".hidden", "a/b", "../x", "a b", "a\\b", "NP", "Np",
        ] {
            assert!(invalid.parse::<ContextName>().is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn namespaces_follow_kubernetes_naming() {
        for valid in ["default", "kube-system", "a", "a1-b2", &"a".repeat(63)] {
            assert!(valid.parse::<Namespace>().is_ok(), "{valid}");
        }
        for invalid in [
            "",
            "-a",
            "a-",
            "Apps",
            "a_b",
            "a.b",
            "../x",
            &"a".repeat(64),
        ] {
            assert!(invalid.parse::<Namespace>().is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn an_invalid_name_in_a_file_is_rejected() {
        assert!(serde_json::from_str::<ContextName>(r#""../x""#).is_err());
        assert!(serde_json::from_str::<ContextName>(r#""NP""#).is_err());
        assert!(serde_json::from_str::<Namespace>(r#""Apps""#).is_err());
        assert_eq!(
            serde_json::to_string(&"np".parse::<ContextName>().unwrap()).unwrap(),
            r#""np""#
        );
    }
}
