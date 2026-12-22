pub mod elog;
pub mod expiring;
pub mod formatters;
pub mod lockout;
pub mod parallel;
pub mod private_fs;
pub mod process;
pub mod select;
pub mod stdmux;
#[cfg(test)]
pub mod test_support;

use crate::aws_sso::ConfigError;
use std::path::{Path, PathBuf};

pub fn resolve_config_dir(config_dir: Option<&Path>) -> Result<PathBuf, ConfigError> {
    match config_dir {
        Some(dir) => Ok(dir.to_path_buf()),
        // Falling back to a temp dir would put credentials somewhere world-writable, so an
        // unlocatable home is an error rather than a guess.
        None => Ok(home::home_dir()
            .ok_or(ConfigError::HomeDirNotFound)?
            .join(".aws-auth")),
    }
}
