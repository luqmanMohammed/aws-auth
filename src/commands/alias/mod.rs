pub mod providers;

use self::providers::{AliasProviderError, ProvideAliases, build_alias_provider_and_load};
use crate::cmd::Alias;
use crate::commands::listing;
use crate::utils::{self, formatters::Column, select};

const COLUMNS: [Column; 4] = [
    Column::new("alias", "Alias"),
    Column::new("accountId", "Account Id"),
    Column::new("role", "Role"),
    Column::new("region", "Region"),
];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error loading config: {0}")]
    Config(#[from] crate::aws_sso::ConfigError),
    #[error("Error loading aliases: {0}")]
    AliasProvider(#[from] AliasProviderError),
    #[error("Alias {0} already exists, set overwrite flag to overwrite existing alias")]
    AliasAlreadyExists(crate::common::Alias),
    #[error(transparent)]
    Listing(#[from] listing::Error),
    #[error("No aliases set, add one with aws-auth alias set")]
    NoAliases,
    #[error("Error selecting alias: {0}")]
    Select(#[from] select::Error),
    #[error("No alias selected")]
    NothingSelected,
}

fn select_alias<'a>(aliases: &[[&'a str; 4]]) -> Result<&'a str, Error> {
    if aliases.is_empty() {
        return Err(Error::NoAliases);
    }
    let width = aliases
        .iter()
        .map(|[alias, ..]| alias.len())
        .max()
        .unwrap_or(0);
    let rows: Vec<String> = aliases
        .iter()
        .map(|[alias, account, role, region]| {
            let row = format!("{alias:<width$}  {account}/{role}");
            if region.is_empty() {
                row
            } else {
                format!("{row}  {region}")
            }
        })
        .collect();

    select::fuzzy_select("Alias", &rows)?
        .map(|index| aliases[index][0])
        .ok_or(Error::NothingSelected)
}

pub fn exec_alias(subcommand: Alias) -> Result<(), Error> {
    match subcommand {
        Alias::Set {
            config,
            alias,
            account,
            role,
            overwrite,
            region,
        } => {
            let config_dir = utils::resolve_config_dir(config.config_dir())?;
            let mut alias_provider = build_alias_provider_and_load(&config_dir)?;
            if alias_provider.get_alias(&alias)?.is_some() && !overwrite {
                return Err(Error::AliasAlreadyExists(alias));
            }
            alias_provider.set_alias(alias, account, role, region)?;
        }
        Alias::Unset { config, alias } => {
            let config_dir = utils::resolve_config_dir(config.config_dir())?;
            let mut alias_provider = build_alias_provider_and_load(&config_dir)?;
            alias_provider.unset_alias(&alias)?;
        }
        Alias::List {
            config,
            formatting,
            select,
        } => {
            let config_dir = utils::resolve_config_dir(config.config_dir())?;
            let alias_provider = build_alias_provider_and_load(&config_dir)?;
            let aliases: Vec<[&str; 4]> = alias_provider.list_aliases()?;
            if select {
                println!("{}", select_alias(&aliases)?);
                return Ok(());
            }
            println!("{}", listing::render(&COLUMNS, aliases, &formatting)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_from_no_aliases_says_how_to_add_one() {
        assert!(matches!(select_alias(&[]), Err(Error::NoAliases)));
    }
}
