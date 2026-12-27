mod eval;
mod exec;

use eval::ExecEvalInputs;
use exec::ExecExecInputs;

use crate::{
    aws_sso::{AwsSsoManagerError, ConfigError, build_sso_mgr_cached},
    cmd::CoreCommands,
    commands::alias::providers::{self, AliasProviderError},
    commands::assume::{ResolveError, resolve_assume_identifier},
    utils::{process, resolve_config_dir},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error resolving assume identifier: {0}")]
    AssumeIdResolver(#[from] ResolveError<AliasProviderError>),
    #[error("Error loading config: {0}")]
    Config(#[from] ConfigError),
    #[error("Error resolving SSO credentials: {0}")]
    AwsSso(Box<AwsSsoManagerError>),
    #[error("Error executing command: {0}")]
    CmdExec(#[from] process::Error),
}

impl From<AwsSsoManagerError> for Error {
    fn from(value: AwsSsoManagerError) -> Self {
        Self::AwsSso(Box::new(value))
    }
}

pub fn exec_core_commands(command: &CoreCommands) -> Result<(), Error> {
    let assume_args = command.assume_role_args();
    let session = &assume_args.session;
    let config_dir = resolve_config_dir(session.sso.dirs.config_dir())?;
    let mut sso_manager = build_sso_mgr_cached(&config_dir, session.sso.dirs.sso_cache_dir())?;
    let mut alias_provider = providers::build_alias_provider(&config_dir);
    let assume_identity = resolve_assume_identifier(
        &mut alias_provider,
        &assume_args.target,
        assume_args.region.as_ref(),
    )?;

    let credentials = sso_manager.assume_role(
        &assume_identity.account,
        &assume_identity.role,
        session.refresh_sts_token,
        session.sso.ignore_cache,
    )?;

    match command {
        CoreCommands::Eval { output, shell, .. } => {
            eval::exec_eval(
                credentials,
                ExecEvalInputs {
                    region: &assume_identity.region,
                    account: &assume_identity.account,
                    output,
                    shell,
                },
            );
        }
        CoreCommands::Exec { arguments, .. } => {
            exec::exec_exec(
                credentials,
                ExecExecInputs {
                    region: &assume_identity.region,
                    arguments: arguments.clone(),
                },
            )?;
        }
    }
    Ok(())
}
