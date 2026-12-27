use crate::aws_sso::{AwsSsoManagerError, ConfigError, ListingCache, build_sso_mgr_cached};
use crate::cmd::Sso;
use crate::commands::listing;
use crate::utils::{formatters::Column, resolve_config_dir};

const ACCOUNT_COLUMNS: [Column; 3] = [
    Column::new("accountId", "Account Id"),
    Column::new("accountName", "Account Name"),
    Column::new("accountEmail", "Account Email"),
];

const ROLE_COLUMNS: [Column; 2] = [
    Column::new("accountId", "Account Id"),
    Column::new("roleName", "Role Name"),
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error loading config: {0}")]
    Config(#[from] ConfigError),
    #[error("Error loading SSO accounts: {0}")]
    AwsSsoManager(Box<AwsSsoManagerError>),
    #[error(transparent)]
    Listing(#[from] listing::Error),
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

            println!(
                "{}",
                listing::render(&ACCOUNT_COLUMNS, accounts, &formatting)?
            );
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

            let roles = roles
                .iter()
                .map(|role| {
                    [
                        role.account_id().unwrap_or_default(),
                        role.role_name().unwrap_or_default(),
                    ]
                })
                .collect::<Vec<_>>();

            println!("{}", listing::render(&ROLE_COLUMNS, roles, &formatting)?);
            Ok(())
        }
    }
}
