use aws_config::Region;

use jiff::Timestamp;

use aws_sdk_ssooidc::config::Credentials;

use crate::cmd::{EvalOutputFormat, EvalShell};

pub struct ExecEvalInputs<'a> {
    pub region: Region,
    pub output: &'a EvalOutputFormat,
    pub shell: &'a EvalShell,
}

pub fn exec_eval(credentials: Credentials, exec_inputs: ExecEvalInputs) {
    match exec_inputs.output {
        EvalOutputFormat::Json => {
            let output = serde_json::json!({
                "access_key_id": credentials.access_key_id(),
                "secret_access_key": credentials.secret_access_key(),
                "region": exec_inputs.region.to_string(),
                "session_token": credentials.session_token(),
                "expiration": expiration(&credentials)
            });
            println!("{}", output)
        }
        EvalOutputFormat::Eval => print!(
            "{}",
            shell_exports(&credentials, &exec_inputs.region, exec_inputs.shell)
        ),
    }
}

fn shell_exports(credentials: &Credentials, region: &Region, shell: &EvalShell) -> String {
    let (prefix, quote) = match shell {
        EvalShell::Sh => ("export ", '\''),
        EvalShell::Powershell => ("$env:", '"'),
    };

    let mut vars = vec![
        ("AWS_ACCESS_KEY_ID", credentials.access_key_id().to_string()),
        (
            "AWS_SECRET_ACCESS_KEY",
            credentials.secret_access_key().to_string(),
        ),
    ];
    if let Some(token) = credentials.session_token() {
        vars.push(("AWS_SESSION_TOKEN", token.to_string()));
    }
    vars.push(("AWS_REGION", region.to_string()));
    vars.push(("AWS_DEFAULT_REGION", region.to_string()));
    if let Some(expiry) = expiration(credentials) {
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
    fn sh_exports_are_single_quoted() {
        let region = Region::new("eu-west-2");

        assert_eq!(
            shell_exports(&credentials(Some("token")), &region, &EvalShell::Sh),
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
        let region = Region::new("eu-west-2");

        assert_eq!(
            shell_exports(&credentials(Some("token")), &region, &EvalShell::Powershell),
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
        let region = Region::new("eu-west-2");

        let exports = shell_exports(&credentials(None), &region, &EvalShell::Sh);

        assert!(!exports.contains("AWS_SESSION_TOKEN"), "{exports}");
    }
}
