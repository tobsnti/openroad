//! The compile errors of `#[derive(Row)]`: a row that reads more columns than
//! its table has, and a field of a type no column reads as. Refresh the
//! expected output with `TRYBUILD=overwrite cargo test -p sro_textdata --test row_derive`.

#[test]
fn rows_that_cannot_be_read_do_not_compile() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/ui/*.rs");
}
