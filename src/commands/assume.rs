use crate::cmd::AssumeTarget;
use crate::commands::alias::providers::ProvideAliases;
use crate::common::{Alias, AssumeIdentifier};

#[derive(Debug)]
pub enum ResolveError<'a, PE: std::error::Error> {
    Provider(PE),
    AliasNotFound(&'a Alias),
}

impl<PE: std::error::Error> std::fmt::Display for ResolveError<'_, PE> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::Provider(err) => write!(f, "Error from assume provider: {err}"),
            ResolveError::AliasNotFound(alias) => write!(f, "Alias {alias} not found"),
        }
    }
}

impl<PE: std::error::Error> std::error::Error for ResolveError<'_, PE> {}

pub fn resolve_assume_identifier<'c, 'p: 'c, A: ProvideAliases>(
    provider: &'p mut A,
    target: &'c AssumeTarget,
) -> Result<AssumeIdentifier<'c>, ResolveError<'c, A::Error>> {
    match target {
        AssumeTarget::Direct { account, role } => Ok(AssumeIdentifier { account, role }),
        AssumeTarget::Alias(alias) => {
            provider.load_aliases().map_err(ResolveError::Provider)?;
            provider
                .get_alias(alias)
                .map_err(ResolveError::Provider)?
                .ok_or(ResolveError::AliasNotFound(alias))
        }
    }
}
