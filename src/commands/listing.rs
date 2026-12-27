use crate::cmd::{FormatArgs, OutputFormat};
use crate::utils::formatters::{
    Column, TabularFormatter, json::JsonFormatter, text::TextFormatter, unknown_fields,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Unknown --omit-fields value(s): {0}")]
    UnknownOmitFields(String),
    #[error("Error formatting the list as json: {0}")]
    Json(#[from] serde_json::Error),
}

/// Renders rows the way the command line asked for.
pub fn render<const N: usize>(
    columns: &[Column; N],
    rows: Vec<[&str; N]>,
    formatting: &FormatArgs,
) -> Result<String, Error> {
    let omit_fields: Vec<&str> = formatting.omit_fields.iter().map(String::as_str).collect();
    let unknown = unknown_fields(columns, &omit_fields);
    if !unknown.is_empty() {
        return Err(Error::UnknownOmitFields(unknown.join(", ")));
    }

    match formatting.output {
        OutputFormat::Json => {
            Ok(JsonFormatter::new(omit_fields, formatting.no_headers).format(columns, rows)?)
        }
        OutputFormat::Text => Ok(
            TextFormatter::new(omit_fields, formatting.no_headers, " | ")
                .format(columns, rows)
                .expect("TextFormatter never fails, it returns a Result to satisfy the trait"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMNS: [Column; 2] = [
        Column::new("accountId", "Account Id"),
        Column::new("role", "Role"),
    ];

    fn rendered(output: OutputFormat, omit: &[&str]) -> Result<String, Error> {
        let formatting = FormatArgs {
            output,
            no_headers: false,
            omit_fields: omit.iter().map(|field| field.to_string()).collect(),
        };
        render(&COLUMNS, vec![["111111111111", "Admin"]], &formatting)
    }

    #[test]
    fn json_is_keyed_by_field_and_text_is_headed_by_heading() {
        assert_eq!(
            rendered(OutputFormat::Json, &[]).unwrap(),
            r#"[{"accountId":"111111111111","role":"Admin"}]"#
        );
        let text = rendered(OutputFormat::Text, &[]).unwrap();
        assert!(text.contains("Account Id"), "{text}");
        assert!(!text.contains("accountId"), "{text}");
    }

    #[test]
    fn a_field_can_be_omitted_by_its_json_name_in_both_formats() {
        for output in [OutputFormat::Json, OutputFormat::Text] {
            let listing = rendered(output, &["accountId"]).unwrap();
            assert!(!listing.contains("111111111111"), "{listing}");
            assert!(listing.contains("Admin"), "{listing}");
        }
    }

    #[test]
    fn unknown_omitted_fields_are_named() {
        assert_eq!(
            rendered(OutputFormat::Text, &["role", "nope", "nah"])
                .unwrap_err()
                .to_string(),
            "Unknown --omit-fields value(s): nope, nah"
        );
    }
}
