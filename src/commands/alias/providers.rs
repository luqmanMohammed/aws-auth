use std::io;

use crate::common::{AccountId, Alias, Region, Role};
use json_alias_provider::JsonAliasProvider;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub type AliasProvider = JsonAliasProvider;
pub type AliasProviderError = io::Error;

/// What an alias stands for.
#[derive(Serialize, Deserialize, Debug)]
pub struct AliasEntry {
    #[serde(rename = "accountId")]
    pub account: AccountId,
    pub role: Role,
    /// Always set by `alias set`; absent only in an alias saved before that was required.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
}

pub trait ProvideAliases {
    type Error: std::error::Error;
    fn get_alias(&self, alias: &Alias) -> Result<Option<&AliasEntry>, Self::Error>;
    fn list_aliases(&self) -> Result<Vec<[&'_ str; 4]>, Self::Error>;
    fn load_aliases(&mut self) -> Result<(), Self::Error>;
    fn set_alias(
        &mut self,
        alias: &Alias,
        account: &AccountId,
        role: &Role,
        region: &Region,
    ) -> Result<(), Self::Error>;
    fn unset_alias(&mut self, alias: &Alias) -> Result<(), Self::Error>;
}

pub fn build_alias_provider(config_dir: &Path) -> AliasProvider {
    JsonAliasProvider::new(config_dir.join("aliases.json"))
}

pub fn build_alias_provider_and_load(
    config_dir: &Path,
) -> Result<AliasProvider, AliasProviderError> {
    let mut provider = JsonAliasProvider::new(config_dir.join("aliases.json"));
    provider.load_aliases()?;
    Ok(provider)
}

pub mod json_alias_provider {

    use super::{AliasEntry, ProvideAliases};
    use crate::common::{AccountId, Alias, Region, Role};
    use std::collections::BTreeMap;
    use std::fs::File;
    use std::io;
    use std::path::PathBuf;

    #[derive(Debug)]
    pub struct JsonAliasProvider {
        file_path: PathBuf,
        aliases: BTreeMap<Alias, AliasEntry>,
    }

    impl JsonAliasProvider {
        pub fn new(file_path: PathBuf) -> Self {
            JsonAliasProvider {
                file_path,
                aliases: BTreeMap::new(),
            }
        }
        fn save_aliases(&self) -> io::Result<()> {
            let contents = serde_json::to_vec(&self.aliases)?;
            crate::utils::private_fs::write_atomic(&self.file_path, &contents)
        }
    }

    impl ProvideAliases for JsonAliasProvider {
        type Error = io::Error;

        fn load_aliases(&mut self) -> io::Result<()> {
            if self.file_path.exists() {
                let file = File::open(&self.file_path)?;
                let reader = io::BufReader::new(file);
                self.aliases = serde_json::from_reader::<
                    io::BufReader<File>,
                    BTreeMap<Alias, AliasEntry>,
                >(reader)?;
            }
            Ok(())
        }

        fn set_alias(
            &mut self,
            alias: &Alias,
            account: &AccountId,
            role: &Role,
            region: &Region,
        ) -> Result<(), Self::Error> {
            let ai = AliasEntry {
                account: account.clone(),
                role: role.clone(),
                region: Some(region.clone()),
            };
            self.aliases.insert(alias.clone(), ai);
            self.save_aliases()
        }

        fn unset_alias(&mut self, alias: &Alias) -> Result<(), Self::Error> {
            self.aliases.remove(alias);
            self.save_aliases()
        }

        fn list_aliases(&self) -> Result<Vec<[&str; 4]>, Self::Error> {
            Ok(self
                .aliases
                .iter()
                .map(|(alias, entry)| {
                    [
                        alias.as_str(),
                        entry.account.as_str(),
                        entry.role.as_str(),
                        entry.region.as_ref().map_or("", Region::as_str),
                    ]
                })
                .collect())
        }

        fn get_alias(&self, alias: &Alias) -> Result<Option<&AliasEntry>, Self::Error> {
            Ok(self.aliases.get(alias))
        }
    }
}
