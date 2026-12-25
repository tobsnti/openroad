//! The server's own tables in `server/data/`: a row in a line, tabs between its
//! columns. A line that begins with `#` is a comment.

/// The rows of `table`.
pub(crate) fn lines(table: &str) -> impl Iterator<Item = &str> {
    table.lines().filter(|line| !line.starts_with('#'))
}

/// The columns of the row `line`. A mistake in the table panics, so the first test
/// that builds a world finds it.
pub(crate) fn columns<const N: usize>(line: &str) -> [&str; N] {
    let columns: Vec<&str> = line.split('\t').collect();
    columns
        .try_into()
        .unwrap_or_else(|_| panic!("columns of `{line}`"))
}
