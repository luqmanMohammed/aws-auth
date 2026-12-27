use super::{Column, TabularFormatter, is_omitted};

pub struct JsonFormatter<'a> {
    omit_fields: Vec<&'a str>,
    no_headers: bool,
}

impl<'a> JsonFormatter<'a> {
    pub fn new(omit_fields: Vec<&'a str>, no_headers: bool) -> Self {
        Self {
            omit_fields,
            no_headers,
        }
    }
}

impl<C> TabularFormatter<C> for JsonFormatter<'_>
where
    C: std::fmt::Display,
    C: serde::Serialize,
{
    type Error = serde_json::Error;
    fn format<'r, I, O>(&self, columns: &[Column], rows: O) -> Result<String, Self::Error>
    where
        C: 'r,
        I: IntoIterator<Item = C> + 'r,
        O: IntoIterator<Item = I> + 'r,
    {
        let omitted: Vec<bool> = columns
            .iter()
            .map(|column| is_omitted(column, &self.omit_fields))
            .collect();

        if self.no_headers {
            let mut json_rows = Vec::new();
            for row in rows {
                let mut json_row = Vec::new();
                for (i, field) in row.into_iter().enumerate() {
                    if omitted[i] {
                        continue;
                    }
                    json_row.push(serde_json::to_value(field)?);
                }
                json_rows.push(json_row);
            }
            serde_json::to_string(&json_rows)
        } else {
            let mut json_rows = Vec::new();
            for row in rows {
                let mut json_row = serde_json::json!({});
                for (i, field) in row.into_iter().enumerate() {
                    if omitted[i] {
                        continue;
                    }
                    json_row[columns[i].field] = serde_json::to_value(field)?;
                }
                json_rows.push(json_row);
            }
            serde_json::to_string(&json_rows)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const COLUMNS: [Column; 2] = [Column::new("name", "Name"), Column::new("age", "Age")];

    #[test]
    fn test_json_formatter() {
        let formatter = JsonFormatter::new(vec!["age"], false);
        let rows = [&["Alice", "30"], &["Bob", "25"]];
        let output = formatter.format(&COLUMNS, rows);
        let expected_output = json!([
            {"name": "Alice"},
            {"name": "Bob"},
        ]);
        assert_eq!(output.unwrap(), expected_output.to_string());

        let formatter = JsonFormatter::new(vec!["age"], true);
        let rows = [&["Alice", "30"], &["Bob", "25"]];
        let output = formatter.format(&COLUMNS, rows);
        let expected_output = json!([["Alice"], ["Bob"],]);
        assert_eq!(output.unwrap(), expected_output.to_string());
    }
}
