pub mod json;
pub mod text;

pub struct Column {
    /// Its key in json output, and its name in `--omit-fields` for every format.
    pub field: &'static str,
    /// Its heading in text output.
    pub heading: &'static str,
}

impl Column {
    pub const fn new(field: &'static str, heading: &'static str) -> Self {
        Self { field, heading }
    }
}

/// Names in `omit_fields` that match no column, so a misspelling is reported rather than
/// silently leaving every column in place.
pub fn unknown_fields<'a>(columns: &[Column], omit_fields: &[&'a str]) -> Vec<&'a str> {
    omit_fields
        .iter()
        .copied()
        .filter(|field| !columns.iter().any(|column| is_omitted(column, &[field])))
        .collect()
}

fn is_omitted(column: &Column, omit_fields: &[&str]) -> bool {
    let name = normalize_field(column.field);
    omit_fields
        .iter()
        .any(|field| normalize_field(field) == name)
}

/// Fields are matched on this form, so that "Account Id", as a text heading spells it, works as
/// well as "accountId".
fn normalize_field(field: &str) -> String {
    field
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

pub trait TabularFormatter<C>
where
    C: std::fmt::Display,
{
    type Error: std::error::Error;
    fn format<'r, I, O>(&self, columns: &[Column], rows: O) -> Result<String, Self::Error>
    where
        C: 'r,
        I: IntoIterator<Item = C> + 'r,
        O: IntoIterator<Item = I> + 'r;
}

// Tests were written by AI (Claude Opus 5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalising_ignores_case_and_spacing() {
        assert_eq!(normalize_field("accountId"), "accountid");
        assert_eq!(normalize_field("Account Id"), "accountid");
        assert_eq!(normalize_field("ACCOUNT ID"), "accountid");
        assert_eq!(normalize_field(" account  id "), "accountid");
    }

    #[test]
    fn a_column_is_omitted_by_its_field_whatever_its_heading() {
        let column = Column::new("cluster", "Name");
        assert!(is_omitted(&column, &["Cluster"]));
        assert!(!is_omitted(&column, &["Name"]));
    }

    #[test]
    fn known_fields_are_accepted_in_either_spelling() {
        let columns = ["alias", "accountId", "role"].map(|field| Column::new(field, "Heading"));
        for name in [
            "role",
            "Role",
            "ROLE",
            "accountId",
            "account id",
            "Account Id",
        ] {
            assert!(
                unknown_fields(&columns, &[name]).is_empty(),
                "{name} should be recognised"
            );
        }
    }

    #[test]
    fn unknown_fields_are_reported() {
        let columns = ["alias", "accountId", "role"].map(|field| Column::new(field, "Heading"));
        assert_eq!(unknown_fields(&columns, &["nope"]), vec!["nope"]);
        assert_eq!(
            unknown_fields(&columns, &["role", "nope", "alias"]),
            vec!["nope"],
            "only the unrecognised name should be returned"
        );
        assert!(unknown_fields(&columns, &[]).is_empty());
    }
}
