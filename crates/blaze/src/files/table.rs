//! CSV and TSV files read into a table for the table view.

use std::path::Path;

/// Every cell's text packed into one string, so a big file doesn't cost a `String` per
/// cell. `ends[i]` is where cell i ends in `text`; `rows[r]` is the index of row r's first
/// cell, with one extra entry at the end.
#[derive(Debug, PartialEq)]
pub struct Table {
    text: String,
    ends: Vec<u32>,
    rows: Vec<u32>,
    columns: usize,
}

impl Table {
    pub fn parse(raw: &str, separator: u8) -> Table {
        let mut table = Table {
            text: String::with_capacity(raw.len()),
            ends: Vec::new(),
            rows: vec![0],
            columns: 0,
        };
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(separator)
            .from_reader(raw.as_bytes());
        let mut record = csv::ByteRecord::new();
        // A broken quote ends the table there; the rows read so far stay.
        while let Ok(true) = reader.read_byte_record(&mut record) {
            for field in record.iter() {
                table.text.push_str(&String::from_utf8_lossy(field));
                table.ends.push(table.text.len() as u32);
            }
            table.columns = table.columns.max(record.len());
            table.rows.push(table.ends.len() as u32);
        }
        table
    }
}

// The table view (coming in the next commits) reads these.
#[allow(dead_code)]
impl Table {
    /// All rows, the header included.
    pub fn rows(&self) -> usize {
        self.rows.len() - 1
    }

    /// The widest row's cell count.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// "" when the row is shorter than `col`.
    pub fn cell(&self, row: usize, col: usize) -> &str {
        let first = self.rows[row] as usize;
        let i = first + col;
        if i >= self.rows[row + 1] as usize {
            return "";
        }
        let start = if i == 0 { 0 } else { self.ends[i - 1] as usize };
        &self.text[start..self.ends[i] as usize]
    }
}

/// `.csv`: ';' if the first line has more ';' than ',', else ','. `.tsv`: tab.
pub fn separator(path: &Path, first_line: &str) -> Option<u8> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "csv" => {
            let count = |c| first_line.matches(c).count();
            Some(if count(';') > count(',') { b';' } else { b',' })
        }
        "tsv" => Some(b'\t'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_cells_keep_commas_and_quotes() {
        let t = Table::parse("name,note\n\"Lee, A\",\"said \"\"hi\"\"\"\n", b',');
        assert_eq!(t.rows(), 2);
        assert_eq!(t.cell(1, 0), "Lee, A");
        assert_eq!(t.cell(1, 1), "said \"hi\"");
    }

    #[test]
    fn short_rows_read_as_empty_cells_and_long_rows_add_columns() {
        let t = Table::parse("a,b,c\n1\n1,2,3,4\n", b',');
        assert_eq!(t.columns(), 4);
        assert_eq!(t.cell(1, 1), "");
        assert_eq!(t.cell(2, 3), "4");
        assert_eq!(t.cell(0, 3), "");
    }

    #[test]
    fn semicolons_are_picked_when_they_outnumber_commas() {
        assert_eq!(separator(Path::new("x.csv"), "a;b;c,d"), Some(b';'));
        assert_eq!(separator(Path::new("x.CSV"), "a,b"), Some(b','));
        assert_eq!(separator(Path::new("x.tsv"), "a\tb"), Some(b'\t'));
        assert_eq!(separator(Path::new("x.txt"), "a,b"), None);
    }

    #[test]
    fn an_empty_file_has_no_rows() {
        let t = Table::parse("", b',');
        assert_eq!(t.rows(), 0);
        assert_eq!(t.columns(), 0);
    }

    #[test]
    fn crlf_line_endings_are_not_part_of_cells() {
        let t = Table::parse("a,b\r\n1,2\r\n", b',');
        assert_eq!(t.cell(1, 1), "2");
    }
}
