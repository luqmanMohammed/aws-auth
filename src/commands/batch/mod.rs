mod exec;
mod output;

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use crate::utils::parallel::{JobError, run_parallel};
use aws_sdk_ssooidc::config::Credentials;
use exec::ExecJob;
use output::{AccountEnd, BatchOutput, Status, Target};
use regex::Regex;

use crate::common::{AccountId, Role};
use crate::{
    aws_sso::{
        AwsSsoManagerError, CacheManager, CacheManagerError, ConfigError, ListingCache,
        build_sso_mgr_manual, cache::ManageCache, load_config,
    },
    cmd::Batch,
    commands::alias::providers::{self, AliasProviderError, ProvideAliases},
    elog,
    utils::resolve_config_dir,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Cache error: {0}")]
    Cache(#[from] CacheManagerError),
    #[error("Error loading config: {0}")]
    Config(#[from] ConfigError),
    #[error("Error getting credentials from AWS SSO: {0}")]
    AwsSso(Box<AwsSsoManagerError>),
    #[error("Provide arguments: {0}")]
    MissingRequiredArg(String),
    #[error("Error getting alias: {0}")]
    AliasProvider(#[from] AliasProviderError),
    #[error("Invalid regex provided: {0}")]
    Regex(#[from] regex::Error),
    #[error("Command Input validation failed: {0}")]
    ValidationFailed(String),
    #[error("No accounts matched the given account ids, aliases or filter")]
    NoAccountsTargeted,
    #[error("Could not resolve credentials for any of the {0} targeted accounts")]
    NoCredentialsResolved(usize),
    #[error("{failed} of {total} accounts failed")]
    JobsFailed { failed: usize, total: usize },
    #[error("Could not prepare the output directory: {0}")]
    OutputDir(std::io::Error),
    #[error("Could not record results: {0}")]
    Results(std::io::Error),
}

impl From<AwsSsoManagerError> for Error {
    fn from(value: AwsSsoManagerError) -> Self {
        Self::AwsSso(Box::new(value))
    }
}

/// Any failed account fails the run, so the exit status does not depend on how many accounts
/// were targeted -- the one thing a caller in a `set -e` script cannot work around.
/// `--allow-partial` is the only way to ask for the weaker rule, where a run counts as a failure
/// only when nothing at all worked.
fn run_failed(failed: usize, total: usize, allow_partial: bool) -> bool {
    if allow_partial {
        failed > 0 && failed == total
    } else {
        failed > 0
    }
}

/// Each account once, in the order first given.
fn unique_accounts(assumes: &[(AccountId, Role)]) -> Vec<&AccountId> {
    let mut seen = HashSet::new();
    assumes
        .iter()
        .map(|(account_id, _)| account_id)
        .filter(|account_id| seen.insert(*account_id))
        .collect()
}

pub fn exec_batch(subcommand: Batch) -> Result<(), Error> {
    let output = match &subcommand {
        Batch::Exec {
            arguments,
            output_mode,
            output_dir,
            ..
        } => {
            exec::ExecJob::validate(arguments)
                .map_err(|err| Error::ValidationFailed(err.to_string()))?;
            BatchOutput::new(output_mode, output_dir.clone()).map_err(Error::OutputDir)?
        }
    };

    let batch_args = subcommand.batch_args();
    let session = &batch_args.session;
    let config_dir = resolve_config_dir(session.sso.dirs.config_dir())?;
    let cache_dir = session.sso.dirs.sso_cache_dir().unwrap_or(&config_dir);
    let config = load_config(&config_dir)?;
    let mut cache_manager = CacheManager::from_config(&config, cache_dir);
    let mut alias_provider = providers::build_alias_provider(&config_dir);
    let mut sso_manager = build_sso_mgr_manual(&mut cache_manager, &config, &config_dir, cache_dir);
    sso_manager.load_cache(session.sso.ignore_cache)?;
    let listing_cache = ListingCache::from_flags(session.sso.ignore_cache, session.refresh_list);

    let grouped_possible_assumes: Vec<(AccountId, Role)> =
        if let Some(ref aliases) = batch_args.aliases {
            alias_provider.load_aliases()?;
            let mut resolved = Vec::with_capacity(aliases.len());
            let mut unknown: Vec<&str> = Vec::new();
            for alias in aliases {
                match alias_provider.get_alias(alias)? {
                    Some(assume_identity) => resolved.push((
                        assume_identity.account.clone(),
                        assume_identity.role.clone(),
                    )),
                    None => unknown.push(alias.as_str()),
                }
            }
            if !unknown.is_empty() {
                let _ = writeln!(
                    io::stderr(),
                    "WARN: {} of {} aliases did not resolve to an account and were skipped: {}",
                    unknown.len(),
                    aliases.len(),
                    unknown.join(", ")
                );
            }
            resolved
        } else {
            let role_order = batch_args
                .role_order
                .as_deref()
                .ok_or(Error::MissingRequiredArg(
                    "Missing required input role_order".to_string(),
                ))?;
            if let Some(account_ids) = &batch_args.account_ids {
                account_ids
                    .iter()
                    .flat_map(|account_id| {
                        role_order
                            .iter()
                            .map(move |role| (account_id.clone(), role.clone()))
                    })
                    .collect::<Vec<_>>()
            } else if let Some(account_name_regex) = &batch_args.account_filter_regex {
                let regex = Regex::new(&format!("^{}", account_name_regex))?;

                sso_manager
                    .list_accounts(listing_cache)?
                    .into_iter()
                    .filter(|ai| ai.account_name().is_some_and(|name| regex.is_match(name)))
                    .filter_map(|ai| ai.account_id()?.parse::<AccountId>().ok())
                    .flat_map(|account_id| {
                        role_order
                            .iter()
                            .map(move |role| (account_id.clone(), role.clone()))
                    })
                    .collect::<Vec<_>>()
            } else {
                sso_manager
                    .list_accounts(listing_cache)?
                    .into_iter()
                    .filter_map(|ai| ai.account_id()?.parse::<AccountId>().ok())
                    .flat_map(|account_id| {
                        role_order
                            .iter()
                            .map(move |role| (account_id.clone(), role.clone()))
                    })
                    .collect::<Vec<_>>()
            }
        };

    if grouped_possible_assumes.is_empty() {
        return Err(Error::NoAccountsTargeted);
    }

    let mut credentials_map: HashMap<&AccountId, (&Role, Credentials)> = HashMap::new();
    for (account_id, role_name) in &grouped_possible_assumes {
        if credentials_map.contains_key(account_id) {
            continue;
        }
        match sso_manager.assume_role(account_id, role_name, false, session.sso.ignore_cache) {
            Ok(credentials) => {
                elog!(
                    batch_args.debug,
                    "Successfully resolved credentials for account {account_id} using the {role_name} role"
                );
                credentials_map.insert(account_id, (role_name, credentials));
            }
            Err(err) => {
                if let AwsSsoManagerError::SsoGetRoleCredentials(_) = err {
                    elog!(
                        batch_args.debug,
                        "Could not resolve credentials for account {account_id} using the {role_name} role: {err}"
                    );
                } else {
                    Err(Error::AwsSso(Box::new(err)))?;
                }
            }
        }
    }

    // Reported unconditionally: a role_order fallback failing is routine, but an account that
    // resolved under no role at all is silently missing from the run.
    let accounts = unique_accounts(&grouped_possible_assumes);
    let targeted = accounts.len();
    let (resolved, skipped): (Vec<&AccountId>, Vec<&AccountId>) = accounts
        .into_iter()
        .partition(|account_id| credentials_map.contains_key(account_id));
    if !skipped.is_empty() {
        let _ = writeln!(
            io::stderr(),
            "WARN: Could not resolve credentials for {} of {} accounts: {}",
            skipped.len(),
            targeted,
            skipped
                .iter()
                .map(|account_id| account_id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    for account_id in &skipped {
        for region in batch_args.regions.iter() {
            output
                .record(
                    Target { account_id, region },
                    None,
                    &AccountEnd::not_run(Status::Unresolved),
                    None,
                )
                .map_err(Error::Results)?;
        }
    }
    if credentials_map.is_empty() {
        return Err(Error::NoCredentialsResolved(targeted));
    }

    cache_manager.commit()?;

    match subcommand {
        Batch::Exec {
            arguments,
            fail_fast,
            allow_partial,
            batch: batch_args,
            ..
        } => {
            let _ = &arguments
                .first()
                .ok_or(Error::MissingRequiredArg("Missing program".to_string()))?;

            let jobs: Vec<_> = resolved
                .into_iter()
                .flat_map(|account_id| {
                    let (role, credentials) = &credentials_map[account_id];
                    let (arguments, output) = (&arguments, &output);
                    batch_args.regions.iter().map(move |region| ExecJob {
                        target: Target { account_id, region },
                        role,
                        arguments,
                        credentials,
                        output,
                    })
                })
                .collect();

            let results = run_parallel(batch_args.parallel, fail_fast, jobs);

            elog!(batch_args.debug, "{results:?}");

            let total = results.len();
            let mut failed = 0;
            let mut skipped = 0;
            for job in &results {
                let role = credentials_map
                    .get(job.job_id.account_id)
                    .map(|(role, _)| *role);
                // A job that ran recorded itself; these never got that far.
                let unrecorded = match &job.result {
                    Ok(_) => None,
                    Err(JobError::Skipped) => {
                        skipped += 1;
                        Some(AccountEnd::not_run(Status::Skipped))
                    }
                    Err(err) => {
                        failed += 1;
                        let _ =
                            writeln!(io::stderr(), "WARN: account {} failed: {err}", job.job_id);
                        matches!(err, JobError::Panicked(_)).then(|| AccountEnd::failed(err))
                    }
                };
                if let Some(end) = unrecorded {
                    output
                        .record(job.job_id, role, &end, None)
                        .map_err(Error::Results)?;
                }
            }
            if skipped > 0 {
                let _ = writeln!(
                    io::stderr(),
                    "WARN: {skipped} of {total} accounts were skipped after --fail-fast"
                );
            }

            if run_failed(failed, total, allow_partial) {
                return Err(Error::JobsFailed { failed, total });
            }
        }
    }

    Ok(())
}

// Tests were written by AI (Claude Opus 5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::{run_failed, unique_accounts};

    #[test]
    fn accounts_keep_the_order_they_were_given_in() {
        let assume = |account: &str, role: &str| (account.parse().unwrap(), role.parse().unwrap());
        let assumes = [
            assume("333333333333", "Admin"),
            assume("111111111111", "Admin"),
            assume("333333333333", "ReadOnly"),
            assume("222222222222", "Admin"),
        ];
        assert_eq!(
            unique_accounts(&assumes),
            ["333333333333", "111111111111", "222222222222"]
        );
    }

    #[test]
    fn one_failure_among_many_fails_the_run_by_default() {
        assert!(run_failed(1, 10, false));
        assert!(run_failed(10, 10, false));
    }

    #[test]
    fn a_run_with_nothing_failing_succeeds() {
        assert!(!run_failed(0, 10, false));
        assert!(!run_failed(0, 10, true));
        assert!(!run_failed(0, 0, true), "no accounts is not a failure");
    }

    #[test]
    fn allow_partial_only_fails_when_every_account_failed() {
        assert!(!run_failed(9, 10, true), "one survivor is enough");
        assert!(run_failed(10, 10, true), "nothing worked");
    }

    #[test]
    fn the_default_does_not_depend_on_how_many_accounts_were_targeted() {
        // The rule --allow-partial opts out of: without it, the same broken command must not
        // report success just because it was pointed at more accounts.
        for total in 1..20 {
            assert!(run_failed(1, total, false), "1 of {total} failed");
        }
    }
}
