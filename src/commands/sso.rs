use crate::aws_sso::{AwsSsoManagerError, ConfigError, ListingCache, build_sso_mgr_cached};
use crate::cmd::Sso;
use crate::utils::formatters;
use crate::utils::{
    formatters::{TabularFormatter, json::JsonFormatter, text::TextFormatter},
    resolve_config_dir,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error loading config: {0}")]
    Config(#[from] ConfigError),
    #[error("Error loading SSO accounts: {0}")]
    AwsSsoManager(Box<AwsSsoManagerError>),
    #[error("Unknown --omit-fields value(s): {0}")]
    UnknownOmitFields(String),
    #[error("Error formatting SSO accounts using json output: {0}")]
    JsonFormatter(#[from] serde_json::Error),
}

impl From<AwsSsoManagerError> for Error {
    fn from(value: AwsSsoManagerError) -> Self {
        Self::AwsSsoManager(Box::new(value))
    }
}

pub fn exec_sso(subcommand: Sso) -> Result<(), Error> {
    match subcommand {
        Sso::ListAccounts {
            session,
            formatting,
        } => {
            let config_dir = resolve_config_dir(session.sso.dirs.config_dir())?;
            let mut sso_manager =
                build_sso_mgr_cached(&config_dir, session.sso.dirs.sso_cache_dir())?;

            let accounts = sso_manager.list_accounts(ListingCache::from_flags(
                session.sso.ignore_cache,
                session.refresh_list,
            ))?;

            let omit_fields: Vec<&str> =
                formatting.omit_fields.iter().map(|v| v.as_str()).collect();
            let unknown = formatters::unknown_fields(
                &["accountId", "accountName", "accountEmail"],
                &omit_fields,
            );
            if !unknown.is_empty() {
                return Err(Error::UnknownOmitFields(unknown.join(", ")));
            }
            let accounts = accounts
                .iter()
                .map(|account| {
                    [
                        account.account_id().unwrap_or_default(),
                        account.account_name().unwrap_or_default(),
                        account.email_address().unwrap_or_default(),
                    ]
                })
                .collect::<Vec<_>>();

            match formatting.output {
                crate::cmd::OutputFormat::Json => {
                    let formatter = JsonFormatter::new(omit_fields, formatting.no_headers);
                    let output = formatter
                        .format(&["accountId", "accountName", "accountEmail"], accounts)
                        .map_err(Error::JsonFormatter)?;
                    println!("{}", output)
                }
                crate::cmd::OutputFormat::Text => {
                    let formatter = TextFormatter::new(omit_fields, formatting.no_headers, " | ");
                    let output = formatter
                        .format(&["Account Id", "Account Name", "Account Email"], accounts)
                        .expect("TextFormatter should not fail");
                    println!("{}", output)
                }
            }
            Ok(())
        }
        Sso::ListAccountRoles {
            session,
            account,
            formatting,
        } => {
            let config_dir = resolve_config_dir(session.sso.dirs.config_dir())?;
            let mut sso_manager =
                build_sso_mgr_cached(&config_dir, session.sso.dirs.sso_cache_dir())?;

            let roles = sso_manager.list_account_roles(
                &account,
                ListingCache::from_flags(session.sso.ignore_cache, session.refresh_list),
            )?;

            let omit_fields: Vec<&str> =
                formatting.omit_fields.iter().map(|v| v.as_str()).collect();
            let unknown = formatters::unknown_fields(&["accountId", "roleName"], &omit_fields);
            if !unknown.is_empty() {
                return Err(Error::UnknownOmitFields(unknown.join(", ")));
            }
            let roles = roles
                .iter()
                .map(|role| {
                    [
                        role.account_id().unwrap_or_default(),
                        role.role_name().unwrap_or_default(),
                    ]
                })
                .collect::<Vec<_>>();

            match formatting.output {
                crate::cmd::OutputFormat::Json => {
                    let formatter = JsonFormatter::new(omit_fields, formatting.no_headers);
                    let output = formatter
                        .format(&["accountId", "roleName"], roles)
                        .map_err(Error::JsonFormatter)?;
                    println!("{}", output)
                }
                crate::cmd::OutputFormat::Text => {
                    let formatter = TextFormatter::new(omit_fields, formatting.no_headers, " | ");
                    let output = formatter
                        .format(&["Account Id", "Role Name"], roles)
                        .expect("TextFormatter should not fail");
                    println!("{}", output)
                }
            }
            Ok(())
        }
    }
}
