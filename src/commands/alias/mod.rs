pub mod providers;

use self::providers::{AliasProviderError, ProvideAliases, build_alias_provider_and_load};
use crate::cmd::Alias;
use crate::utils::formatters;
use crate::utils::formatters::TabularFormatter;
use crate::utils::formatters::text::TextFormatter;
use crate::utils::{self, formatters::json::JsonFormatter, select};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Error loading config: {0}")]
    Config(#[from] crate::aws_sso::ConfigError),
    #[error("Error loading aliases: {0}")]
    AliasProvider(#[from] AliasProviderError),
    #[error("Alias {0} already exists, set overwrite flag to overwrite existing alias")]
    AliasAlreadyExists(crate::common::Alias),
    #[error("Unknown --omit-fields value(s): {0}")]
    UnknownOmitFields(String),
    #[error("Error formating aliases list using json output: {0}")]
    JsonFormatter(#[from] serde_json::Error),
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
            alias_provider
                .set_alias(&alias, &account, &role, region.as_ref())
                .map_err(Error::AliasProvider)?;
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
            let omit_fields: Vec<&str> =
                formatting.omit_fields.iter().map(|v| v.as_str()).collect();
            let unknown =
                formatters::unknown_fields(&["alias", "accountId", "role", "region"], &omit_fields);
            if !unknown.is_empty() {
                return Err(Error::UnknownOmitFields(unknown.join(", ")));
            }

            match formatting.output {
                crate::cmd::OutputFormat::Json => {
                    let formatter = JsonFormatter::new(omit_fields, formatting.no_headers);
                    let output =
                        formatter.format(&["alias", "accountId", "role", "region"], aliases)?;
                    println!("{}", output)
                }
                crate::cmd::OutputFormat::Text => {
                    let formatter = TextFormatter::new(omit_fields, formatting.no_headers, " | ");
                    let output = formatter
                        .format(&["Alias", "Account Id", "Role", "Region"], aliases)
                        .expect("TextFormatter doesnt error. Returns result to satisfy trait");
                    println!("{}", output)
                }
            }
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
