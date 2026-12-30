use crate::common::Region;
use crate::utils::process::{Error, run_with_env};
use aws_sdk_sso::config::Credentials;
use std::collections::HashMap;

pub struct ExecExecInputs<'a> {
    pub region: Option<&'a Region>,
    pub arguments: &'a [String],
}

pub type Result = std::result::Result<(), Error>;

pub fn exec_exec(credentials: Credentials, exec_inputs: ExecExecInputs) -> Result {
    let mut envs = HashMap::new();

    if let Some(region) = exec_inputs.region {
        envs.insert("AWS_REGION", region.as_str());
        envs.insert("AWS_DEFAULT_REGION", region.as_str());
    }
    envs.insert("AWS_ACCESS_KEY_ID", credentials.access_key_id());
    envs.insert("AWS_SECRET_ACCESS_KEY", credentials.secret_access_key());
    if let Some(session_token) = credentials.session_token() {
        envs.insert("AWS_SESSION_TOKEN", session_token);
    }

    let exit_code = run_with_env(exec_inputs.arguments, envs)?;

    std::process::exit(exit_code)
}
