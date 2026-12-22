//! `cargo xtask layers` against small metadata files: green on a clean
//! workspace, red on a program that depends on a program and on `bevy` in the
//! tree of a bevy-free crate.

use std::process::Command;

fn layers(metadata: &str) -> (bool, String) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args([
            "layers",
            "--layers",
            &format!("{dir}/layers.toml"),
            "--metadata",
            &format!("{dir}/{metadata}.json"),
        ])
        .output()
        .expect("xtask runs");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn a_clean_workspace_is_green_even_when_the_client_turns_bevy_on_in_packets() {
    let (ok, out) = layers("ok");
    assert!(ok, "{out}");
}

#[test]
fn the_server_depending_on_the_client_is_red() {
    let (ok, out) = layers("server_to_client");
    assert!(!ok);
    assert!(
        out.contains("server (level 3) depends on client (level 3)"),
        "{out}"
    );
}

#[test]
fn bevy_in_the_tree_of_sro_net_is_red() {
    let (ok, out) = layers("bevy_in_sro_net");
    assert!(!ok);
    assert!(
        out.contains("sro_net is bevy_frei but reaches bevy: sro_net -> bevy"),
        "{out}"
    );
}

#[test]
fn a_default_feature_that_turns_bevy_on_is_red_for_every_crate_above_it() {
    let (ok, out) = layers("bevy_by_default");
    assert!(!ok);
    assert!(
        out.contains("server is bevy_frei but reaches bevy: server -> sro_net -> packets -> bevy"),
        "{out}"
    );
}
