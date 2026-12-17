#![warn(unused_extern_crates)]

mod alias_providers;
mod aws;
mod aws_sso;
mod cmd;
mod commands;
mod common;
mod utils;

use clap::Parser;
use cmd::{Cli, Commands};
use commands::{
    alias::exec_alias,
    batch::exec_batch,
    core::exec_core_commands,
    eks::exec_eks,
    init::{self, ExecInitInputs},
    logout::exec_logout,
    sso::exec_sso,
    unlock::exec_unlock,
};

use std::error::Error;
use std::process::ExitCode;

fn error_to_string(error: impl Error) -> String {
    error.to_string()
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("aws-auth: {}", err.trim_end());
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let cli = Cli::parse().validate().unwrap_or_else(|err| err.exit());
    match cli.command {
        Commands::Init {
            sso_start_url,
            sso_region,
            retry_interval,
            config,
            recreate,
            create_token_retry_threshold,
            create_token_lock_decay,
            account_cache_ttl,
            update,
            no_browser,
            cache_backend,
        } => {
            init::exec_init(ExecInitInputs {
                config_dir: config.config_dir,
                recreate,
                sso_start_url,
                sso_region,
                retry_interval,
                create_token_lock_decay,
                account_cache_ttl,
                create_token_retry_threshold,
                update,
                no_browser,
                cache_backend,
            })
            .map_err(error_to_string)?;
        }
        Commands::Core(command) => exec_core_commands(&command).map_err(error_to_string)?,
        Commands::Eks { subcommand } => exec_eks(subcommand).map_err(error_to_string)?,
        Commands::Alias { subcommand } => exec_alias(subcommand).map_err(error_to_string)?,
        Commands::Sso { subcommand } => exec_sso(subcommand).map_err(error_to_string)?,
        Commands::Batch { subcommand } => exec_batch(subcommand).map_err(error_to_string)?,
        Commands::Unlock { config } => exec_unlock(config.config_dir()).map_err(error_to_string)?,
        Commands::Logout { config, cache_dir } => {
            exec_logout(config.config_dir(), cache_dir.as_deref()).map_err(error_to_string)?
        }
    }
    Ok(())
}
