//! Layout cases: one synthetic body per exact reading path of the original
//! client's reader (zeros and the boundary values its conditions test, never
//! captured bytes), and for a client → server opcode a zero body of its
//! builder's width. Every body has to decode and re-encode byte for byte
//! (`packets::judge`), so a type that reads too little, reads too much or
//! writes back something else fails here. One table per feature group under
//! `tests/layout_cases/`, an opcode and the body in hex per line.

use packets::judge::{judge, Verdict};

#[test]
fn every_layout_case_is_exact() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/layout_cases");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).expect("the layout cases directory") {
        let path = entry.expect("a directory entry").path();
        let text = std::fs::read_to_string(&path).expect("a readable table");
        for line in text.lines() {
            let (opcode, body) = line.split_once('\t').expect("opcode<TAB>body");
            let opcode = u16::from_str_radix(opcode.trim_start_matches("0x"), 16).expect("opcode");
            let body: Vec<u8> = (0..body.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&body[i..i + 2], 16).expect("hex body"))
                .collect();
            let verdict = judge(opcode, &body);
            assert_eq!(verdict, Verdict::Exact, "{}: {line}", path.display());
            checked += 1;
        }
    }
    assert!(checked > 0, "no layout cases under {dir}");
}
