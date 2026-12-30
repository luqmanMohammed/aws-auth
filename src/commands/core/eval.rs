use crate::common::{AccountId, Region};
use aws_sdk_ssooidc::config::Credentials;
use jiff::Timestamp;

use serde::Serialize;

use crate::cmd::{EvalOutputFormat, EvalShell};

pub struct ExecEvalInputs<'a> {
    pub region: Option<&'a Region>,
    pub account: &'a AccountId,
    pub output: &'a EvalOutputFormat,
    pub shell: &'a EvalShell,
}

/// The shape AWS SDKs read from a `credential_process`, so `aws-auth eval -o json` can be one.
/// Region is not part of it, and is left out when none was chosen; SDKs ignore keys they do
/// not know.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct CredentialProcess<'a> {
    version: u8,
    access_key_id: &'a str,
    secret_access_key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_token: Option<&'a str>,
    expiration: Option<String>,
    account_id: &'a AccountId,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<&'a str>,
}

impl<'a> CredentialProcess<'a> {
    fn new(
        credentials: &'a Credentials,
        region: Option<&'a Region>,
        account_id: &'a AccountId,
    ) -> Self {
        Self {
            version: 1,
            access_key_id: credentials.access_key_id(),
            secret_access_key: credentials.secret_access_key(),
            session_token: credentials.session_token(),
            expiration: expiration(credentials),
            account_id,
            region: region.map(Region::as_str),
        }
    }
}

pub fn exec_eval(credentials: Credentials, exec_inputs: ExecEvalInputs) {
    match exec_inputs.output {
        EvalOutputFormat::Json => {
            let output =
                CredentialProcess::new(&credentials, exec_inputs.region, exec_inputs.account);
            println!(
                "{}",
                serde_json::to_string(&output).expect("strings and a number always serialize")
            )
        }
        EvalOutputFormat::Eval => print!(
            "{}",
            shell_exports(&credentials, exec_inputs.region, exec_inputs.shell)
        ),
    }
}

fn shell_exports(credentials: &Credentials, region: Option<&Region>, shell: &EvalShell) -> String {
    let (prefix, quote) = match shell {
        EvalShell::Sh => ("export ", '\''),
        EvalShell::Powershell => ("$env:", '"'),
    };

    let expiry = expiration(credentials);
    let mut vars = vec![
        ("AWS_ACCESS_KEY_ID", credentials.access_key_id()),
        ("AWS_SECRET_ACCESS_KEY", credentials.secret_access_key()),
    ];
    if let Some(token) = credentials.session_token() {
        vars.push(("AWS_SESSION_TOKEN", token));
    }
    if let Some(region) = region {
        vars.push(("AWS_REGION", region.as_str()));
        vars.push(("AWS_DEFAULT_REGION", region.as_str()));
    }
    if let Some(expiry) = &expiry {
        vars.push(("AWS_AUTH_SESSION_EXPIRATION", expiry));
    }

    vars.iter()
        .map(|(name, value)| format!("{prefix}{name}={quote}{value}{quote}\n"))
        .collect()
}

fn expiration(credentials: &Credentials) -> Option<String> {
    let expiry = Timestamp::try_from(credentials.expiry()?).ok()?;
    Some(format!("{expiry:.0}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn credentials(token: Option<&str>) -> Credentials {
        let expiry = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        Credentials::new(
            "id",
            "secret",
            token.map(str::to_string),
            Some(expiry),
            "test",
        )
    }

    #[test]
    fn the_expiration_is_rfc3339_utc_truncated_to_whole_seconds() {
        let expiry = UNIX_EPOCH + Duration::new(1_800_000_000, 987_654_321);
        let credentials = Credentials::new("id", "secret", None, Some(expiry), "test");

        assert_eq!(
            expiration(&credentials).as_deref(),
            Some("2027-01-15T08:00:00Z")
        );
    }

    #[test]
    fn json_is_in_the_credential_process_shape() {
        let region: Region = "eu-west-2".parse().unwrap();

        let credentials = credentials(Some("token"));

        assert_eq!(
            serde_json::to_value(CredentialProcess::new(
                &credentials,
                Some(&region),
                &"111111111111".parse().unwrap()
            ))
            .unwrap(),
            serde_json::json!({
                "Version": 1,
                "AccessKeyId": "id",
                "SecretAccessKey": "secret",
                "SessionToken": "token",
                "Expiration": "2027-01-15T08:00:00Z",
                "AccountId": "111111111111",
                "Region": "eu-west-2",
            })
        );
    }

    #[test]
    fn json_leaves_out_a_missing_session_token() {
        let region: Region = "eu-west-2".parse().unwrap();

        let credentials = credentials(None);

        let json = serde_json::to_value(CredentialProcess::new(
            &credentials,
            Some(&region),
            &"111111111111".parse().unwrap(),
        ))
        .unwrap();

        assert!(json.get("SessionToken").is_none(), "{json}");
    }

    #[test]
    fn sh_exports_are_single_quoted() {
        let region: Region = "eu-west-2".parse().unwrap();

        assert_eq!(
            shell_exports(&credentials(Some("token")), Some(&region), &EvalShell::Sh),
            "export AWS_ACCESS_KEY_ID='id'\n\
             export AWS_SECRET_ACCESS_KEY='secret'\n\
             export AWS_SESSION_TOKEN='token'\n\
             export AWS_REGION='eu-west-2'\n\
             export AWS_DEFAULT_REGION='eu-west-2'\n\
             export AWS_AUTH_SESSION_EXPIRATION='2027-01-15T08:00:00Z'\n"
        );
    }

    #[test]
    fn powershell_sets_env_double_quoted() {
        let region: Region = "eu-west-2".parse().unwrap();

        assert_eq!(
            shell_exports(
                &credentials(Some("token")),
                Some(&region),
                &EvalShell::Powershell
            ),
            "$env:AWS_ACCESS_KEY_ID=\"id\"\n\
             $env:AWS_SECRET_ACCESS_KEY=\"secret\"\n\
             $env:AWS_SESSION_TOKEN=\"token\"\n\
             $env:AWS_REGION=\"eu-west-2\"\n\
             $env:AWS_DEFAULT_REGION=\"eu-west-2\"\n\
             $env:AWS_AUTH_SESSION_EXPIRATION=\"2027-01-15T08:00:00Z\"\n"
        );
    }

    #[test]
    fn no_session_token_line_without_a_token() {
        let region: Region = "eu-west-2".parse().unwrap();

        let exports = shell_exports(&credentials(None), Some(&region), &EvalShell::Sh);

        assert!(!exports.contains("AWS_SESSION_TOKEN"), "{exports}");
    }

    #[test]
    fn no_region_is_set_without_one() {
        let credentials = credentials(Some("token"));
        let exports = shell_exports(&credentials, None, &EvalShell::Sh);
        assert!(!exports.contains("REGION"), "{exports}");

        let json = serde_json::to_value(CredentialProcess::new(
            &credentials,
            None,
            &"111111111111".parse().unwrap(),
        ))
        .unwrap();
        assert!(json.get("Region").is_none(), "{json}");
    }
}
