use super::context_manager::{Cluster, ContextManager, SavedContext};
use super::names::{ContextName, Namespace};
use super::{Error, describe_endpoint};
use crate::alias_providers::build_alias_provider;
use crate::aws::eks::EksSdkAdapter;
use crate::aws_sso::build_sso_mgr_cached;
use crate::cmd::{EksContext, FormatArgs, OutputFormat, RoleSessionArgs};
use crate::utils::formatters::{self, TabularFormatter, json::JsonFormatter, text::TextFormatter};
use crate::utils::resolve_assume_identifier;
use aws_config::Region;
use dialoguer::FuzzySelect;
use dialoguer::console::Term;
use dialoguer::theme::ColorfulTheme;
use std::path::Path;

const LIST_FIELDS: [&str; 6] = [
    "name",
    "accountId",
    "role",
    "region",
    "cluster",
    "namespace",
];
const LIST_HEADERS: [&str; 6] = [
    "Name",
    "Account Id",
    "Role",
    "Region",
    "Cluster",
    "Namespace",
];

fn select_context(contexts: &[(ContextName, SavedContext)]) -> Result<ContextName, Error> {
    if contexts.is_empty() {
        return Err(Error::NoContexts);
    }
    // Keys are read from the controlling terminal whatever stderr is, so without this the
    // picker waits for input it never draws.
    let term = Term::stderr();
    if !term.is_term() {
        return Err(Error::NotATerminal);
    }

    let width = contexts
        .iter()
        .map(|(name, _)| name.as_str().len())
        .max()
        .unwrap_or(0);
    let rows: Vec<String> = contexts
        .iter()
        .map(|(name, saved)| {
            let cluster = &saved.cluster;
            format!(
                "{:<width$}  {}/{}  {} ({})",
                name.as_str(),
                cluster.account,
                cluster.role,
                cluster.name,
                cluster.region
            )
        })
        .collect();

    let chosen = FuzzySelect::with_theme(&ColorfulTheme::default())
        .with_prompt("EKS context")
        .items(&rows)
        .default(0)
        .interact_on_opt(&term)
        .map_err(Error::Select)?;

    chosen
        .map(|index| contexts[index].0.clone())
        .ok_or(Error::NothingSelected)
}

fn list_contexts(
    contexts: &[(ContextName, SavedContext)],
    formatting: &FormatArgs,
) -> Result<(), Error> {
    let rows: Vec<[&str; 6]> = contexts
        .iter()
        .map(|(name, saved)| {
            [
                name.as_str(),
                saved.cluster.account.as_str(),
                saved.cluster.role.as_str(),
                saved.cluster.region.as_str(),
                saved.cluster.name.as_str(),
                saved.namespace.as_ref().map_or("", Namespace::as_str),
            ]
        })
        .collect();
    let omit_fields: Vec<&str> = formatting.omit_fields.iter().map(|v| v.as_str()).collect();
    let unknown = formatters::unknown_fields(&LIST_FIELDS, &omit_fields);
    if !unknown.is_empty() {
        return Err(Error::UnknownOmitFields(unknown.join(", ")));
    }

    match formatting.output {
        OutputFormat::Json => {
            let formatter = JsonFormatter::new(omit_fields, formatting.no_headers);
            let output = formatter
                .format(&LIST_FIELDS, rows)
                .map_err(Error::JsonFormatter)?;
            println!("{}", output)
        }
        OutputFormat::Text => {
            let formatter = TextFormatter::new(omit_fields, formatting.no_headers, " | ");
            let output = formatter
                .format(&LIST_HEADERS, rows)
                .expect("TextFormatter doesnt error. Returns result to satisfy trait");
            println!("{}", output)
        }
    }
    Ok(())
}

/// Builds EKS clients for clusters' roles through one SSO manager, so a run touching several
/// contexts signs in at most once.
fn eks_client_factory(
    session: &RoleSessionArgs,
    config_dir: &Path,
) -> Result<impl FnMut(&Cluster) -> Result<EksSdkAdapter, Error>, Error> {
    let mut sso_manager = build_sso_mgr_cached(config_dir, session.sso.dirs.sso_cache_dir())?;
    let refresh_sts_token = session.refresh_sts_token;
    let session_ignore_cache = session.sso.ignore_cache;
    let mut first_role = true;
    Ok(move |cluster: &Cluster| {
        // --ignore-cache starts the run from a fresh sign-in; later roles reuse it.
        let ignore_cache = session_ignore_cache && first_role;
        first_role = false;
        let credentials = sso_manager.assume_role(
            &cluster.account,
            &cluster.role,
            refresh_sts_token,
            ignore_cache,
        )?;
        Ok(EksSdkAdapter::new(
            Region::new(cluster.region.clone()),
            credentials,
        ))
    })
}

pub fn exec_context(subcommand: EksContext, config_dir: &Path) -> Result<(), Error> {
    let contexts = ContextManager::new(config_dir);
    match subcommand {
        EksContext::Set {
            assume,
            name,
            cluster,
            namespace,
            overwrite,
        } => {
            // Refused before signing in; set checks again once the network calls are done.
            if !overwrite && contexts.exists(&name)? {
                return Err(Error::ContextAlreadyExists(name.to_string()));
            }

            let mut alias_provider = build_alias_provider(config_dir);
            let identity = resolve_assume_identifier(&mut alias_provider, &assume.assume_input)
                .map_err(|err| Error::AssumeIdResolver(err.to_string()))?;
            let cluster = Cluster {
                account: identity.account.to_string(),
                role: identity.role.to_string(),
                region: assume.region,
                name: cluster,
            };

            let sso_cache_dir = assume
                .session
                .sso
                .dirs
                .sso_cache_dir()
                .map(std::path::absolute)
                .transpose()
                .map_err(Error::SsoDirs)?;

            let binary = std::env::current_exe().map_err(Error::CurrentExe)?;

            let mut eks_client = eks_client_factory(&assume.session, config_dir)?;
            let endpoint = describe_endpoint(&eks_client(&cluster)?, &cluster.name)?;
            let saved = SavedContext {
                cluster,
                namespace,
                sso_cache_dir,
                binary,
                endpoint,
            };
            contexts.set(&name, &saved, overwrite)
        }
        EksContext::Unset { name, .. } => contexts.unset(&name),
        EksContext::List {
            formatting,
            select,
            path,
            ..
        } => {
            let all = contexts.list()?;
            match (select, path) {
                (false, false) => list_contexts(&all, &formatting),
                (true, false) => {
                    println!("{}", select_context(&all)?);
                    Ok(())
                }
                (true, true) => {
                    let name = select_context(&all)?;
                    println!("{}", contexts.kubeconfig(&name, None)?.display());
                    Ok(())
                }
                (false, true) => unreachable!("Clap requires --select with --path"),
            }
        }
        EksContext::Path {
            name, namespace, ..
        } => {
            println!(
                "{}",
                contexts.kubeconfig(&name, namespace.as_ref())?.display()
            );
            Ok(())
        }
        EksContext::Refresh { session, names } => {
            let binary = std::env::current_exe().map_err(Error::CurrentExe)?;
            let eks_client = eks_client_factory(&session, config_dir)?;
            contexts.refresh(&names, &binary, eks_client)
        }
    }
}
