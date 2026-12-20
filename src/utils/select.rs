use dialoguer::FuzzySelect;
use dialoguer::console::Term;
use dialoguer::theme::ColorfulTheme;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the picker needs a terminal on stderr")]
    NotATerminal,
    #[error("{0}")]
    Dialog(#[from] dialoguer::Error),
}

/// Draws on stderr, so stdout carries only what the caller prints for the choice and the
/// shell scripts can capture it with `$(...)`. None when the picker is cancelled.
pub fn fuzzy_select(prompt: &str, rows: &[String]) -> Result<Option<usize>, Error> {
    // Keys are read from the controlling terminal whatever stderr is, so without this the
    // picker waits for input it never draws.
    let term = Term::stderr();
    if !term.is_term() {
        return Err(Error::NotATerminal);
    }

    Ok(FuzzySelect::with_theme(&ColorfulTheme::default())
        .with_prompt(prompt)
        .items(rows)
        .default(0)
        .interact_on_opt(&term)?)
}
