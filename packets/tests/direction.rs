//! A packet used in the wrong direction is a compile error.
//!
//! The expected error text is part of the test. When a newer compiler words it
//! differently, `TRYBUILD=overwrite cargo test -p packets --test direction`
//! writes the new one; read it before committing.

#[test]
fn a_wrong_direction_does_not_compile() {
    trybuild::TestCases::new().compile_fail("tests/ui/wrong_direction.rs");
}
