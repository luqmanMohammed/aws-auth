use super::{Column, TabularFormatter, is_omitted};

pub struct TextFormatter<'a> {
    omit_fields: Vec<&'a str>,
    no_headers: bool,
    separator: &'a str,
}

impl<'a> TextFormatter<'a> {
    pub fn new(omit_fields: Vec<&'a str>, no_headers: bool, separator: &'a str) -> Self {
        Self {
            omit_fields,
            no_headers,
            separator,
        }
    }
}

impl<C> TabularFormatter<C> for TextFormatter<'_>
where
    C: std::fmt::Display,
{
    type Error = std::io::Error;
    fn format<'r, I, O>(&self, columns: &[Column], rows: O) -> Result<String, Self::Error>
    where
        C: 'r,
        I: IntoIterator<Item = C> + 'r,
        O: IntoIterator<Item = I> + 'r,
    {
        let shown: Vec<(usize, &Column)> = columns
            .iter()
            .enumerate()
            .filter(|(_, column)| !is_omitted(column, &self.omit_fields))
            .collect();
        // A row may be shorter than the columns, which leaves its last cells empty.
        let vrows: Vec<Vec<String>> = rows
            .into_iter()
            .map(|row| {
                let row: Vec<String> = row.into_iter().map(|cell| cell.to_string()).collect();
                shown
                    .iter()
                    .map(|(i, _)| row.get(*i).cloned().unwrap_or_default())
                    .collect()
            })
            .collect();
        let widths: Vec<usize> = shown
            .iter()
            .enumerate()
            .map(|(i, (_, column))| {
                let widest_cell = vrows.iter().map(|row| row[i].len()).max().unwrap_or(0);
                column.heading.len().max(widest_cell)
            })
            .collect();

        let mut output = String::new();
        if !self.no_headers {
            for (i, (_, column)) in shown.iter().enumerate() {
                output.push_str("\x1b[1m");
                output.push_str(column.heading);
                output.push_str("\x1b[0m");
                if i != shown.len() - 1 {
                    output.push_str(&" ".repeat(widths[i] - column.heading.len()));
                    output.push_str(self.separator);
                }
            }
            if !shown.is_empty() {
                let rule = widths.iter().sum::<usize>() + (shown.len() - 1) * self.separator.len();
                output.push('\n');
                output.push_str(&"-".repeat(rule));
                output.push('\n');
            }
        }

        'outer: for (ri, row) in vrows.iter().enumerate() {
            for (i, cell) in row.iter().enumerate() {
                output.push_str(cell);
                if i != shown.len() - 1 {
                    output.push_str(&" ".repeat(widths[i] - cell.len()));
                    output.push_str(self.separator);
                } else if ri == vrows.len() - 1 {
                    break 'outer;
                } else {
                    output.push('\n');
                }
            }
        }

        Ok(output)
    }
}

// Tests were written by AI (Claude Opus 5), not reviewed by Author
#[cfg(test)]
mod tests {
    use super::*;

    fn columns<const N: usize>(fields: [&'static str; N]) -> [Column; N] {
        fields.map(|field| Column::new(field, field))
    }

    fn render(omit: Vec<&str>, columns: &[Column], rows: Vec<Vec<&str>>) -> String {
        TextFormatter::new(omit, true, " | ")
            .format(columns, rows)
            .expect("the text formatter does not fail")
    }

    #[test]
    fn renders_every_column_separated() {
        let out = render(vec![], &columns(["a", "b"]), vec![vec!["1", "2"]]);
        assert_eq!(out, "1 | 2");
    }

    #[test]
    fn omitting_a_column_drops_it() {
        let out = render(vec!["b"], &columns(["a", "b"]), vec![vec!["1", "2"]]);
        assert_eq!(out, "1");
    }

    #[test]
    fn omitting_goes_by_the_field_not_the_heading() {
        let columns = [
            Column::new("name", "Context"),
            Column::new("cluster", "Name"),
        ];
        let out = render(vec!["name"], &columns, vec![vec!["np", "np-london"]]);
        assert_eq!(out, "np-london");
    }

    #[test]
    fn omitting_matches_regardless_of_case_or_spacing() {
        let out = render(
            vec!["ACCOUNT ID"],
            &columns(["alias", "accountId"]),
            vec![vec!["x", "1"]],
        );
        assert_eq!(out, "x");
    }

    #[test]
    fn columns_are_padded_to_the_widest_value() {
        let out = render(
            vec![],
            &columns(["a", "b"]),
            vec![vec!["short", "1"], vec!["muchlonger", "2"]],
        );
        for line in out.lines() {
            assert!(
                line.contains(" | "),
                "each row keeps the separator: {line:?}"
            );
        }
        let widths: Vec<usize> = out
            .lines()
            .map(|line| line.split(" | ").next().unwrap().len())
            .collect();
        assert_eq!(
            widths,
            vec![10, 10],
            "first column padded to the widest value"
        );
    }

    #[test]
    fn empty_values_do_not_break_alignment() {
        let out = render(
            vec![],
            &columns(["a", "b"]),
            vec![vec!["", ""], vec!["xx", "yy"]],
        );
        assert_eq!(out.lines().count(), 2);
    }

    #[test]
    fn a_row_shorter_than_the_headers_does_not_panic() {
        // Column widths used to be measured by indexing directly into the row.
        let out = render(vec![], &columns(["a", "b", "c"]), vec![vec!["only-one"]]);
        assert!(out.contains("only-one"));
    }

    #[test]
    fn headers_are_included_when_not_suppressed() {
        let out = TextFormatter::new(vec![], false, " | ")
            .format(&columns(["Alias", "Role"]), vec![vec!["x", "y"]])
            .expect("the text formatter does not fail");
        assert!(
            out.contains("Alias"),
            "header row should be present: {out:?}"
        );
        assert!(
            out.contains('-'),
            "a rule should separate headers from rows"
        );
    }

    #[test]
    fn no_rows_still_renders_headers() {
        let out = TextFormatter::new(vec![], false, " | ")
            .format(&columns(["Alias"]), Vec::<Vec<&str>>::new())
            .expect("the text formatter does not fail");
        assert!(out.contains("Alias"));
    }
}
