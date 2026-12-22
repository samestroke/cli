//! Runs `samestroke import` on the sample Java project in `fixtures/java-shop`.

use std::process::Command;

const SHOP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/java-shop");

fn import(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_samestroke"))
        .arg("import")
        .args(args)
        .output()
        .unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("syntax errors"), "{stderr}");
    String::from_utf8(out.stdout).unwrap()
}

/// Expected output is `tests/java-shop.puml`; regenerate it with
/// `cargo run -- import fixtures/java-shop -o tests/java-shop.puml`.
#[test]
fn java_project_matches_expected_diagram() {
    assert_eq!(import(&[SHOP]), include_str!("java-shop.puml"));
}

#[test]
fn test_sources_are_included_on_request() {
    let declaration = "class OrderServiceTest";
    assert!(!import(&[SHOP]).contains(declaration));
    assert!(import(&[SHOP, "--tests"]).contains(declaration));
}
