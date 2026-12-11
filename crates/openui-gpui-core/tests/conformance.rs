//! Conformance fixture discovery.
//!
//! The fixtures live under `tests/fixtures/1.0/`. Set `OPENUI_FIXTURES` to
//! point at another fixture root.
//!
//! This file grows into the full conformance runner as the engine modules
//! land; for now it verifies harness wiring and fixture integrity.

mod support;

use std::path::{Path, PathBuf};

/// The eight conformance areas and their upstream case counts.
const AREAS: [(&str, usize); 8] = [
    ("grammar", 7),
    ("streaming", 4),
    ("evaluation", 9),
    ("state", 5),
    ("actions", 10),
    ("errors", 12),
    ("entry", 7),
    ("editing", 5),
];

const TOTAL_CASES: usize = 59;

fn fixtures_root() -> PathBuf {
    support::fixtures_root()
}

fn case_dirs(area: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(area)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", area.display()))
        .map(|entry| entry.expect("readable directory entry").path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

#[test]
fn discovers_every_upstream_fixture() {
    let root = fixtures_root();
    assert!(
        root.is_dir(),
        "fixture root not found at {}; set OPENUI_FIXTURES",
        root.display()
    );

    let library_text = std::fs::read_to_string(root.join("library.json")).expect("library.json");
    let library: serde_json::Value =
        serde_json::from_str(&library_text).expect("valid library JSON");
    assert_eq!(library["root"], "Stack");

    let mut total = 0;
    for (area, expected_cases) in AREAS {
        let area_dir = root.join(area);
        assert!(area_dir.is_dir(), "missing fixture area {area}");
        let cases = case_dirs(&area_dir);
        assert_eq!(
            cases.len(),
            expected_cases,
            "unexpected case count in {area}"
        );

        for case in &cases {
            let validation_path = case.join("validation.json");
            if validation_path.is_file() {
                // Rule-only cases carry no program and no expected tree.
                let value: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(&validation_path).expect("validation.json"),
                )
                .unwrap_or_else(|error| panic!("{}: {error}", validation_path.display()));
                let rule_cases = value["cases"].as_array().unwrap_or_else(|| {
                    panic!("{} must hold a cases array", validation_path.display())
                });
                assert!(!rule_cases.is_empty());
                for rule_case in rule_cases {
                    assert!(rule_case["rules"].is_object(), "rules must be an object");
                    assert!(rule_case["valid"].is_boolean(), "valid must be a boolean");
                }
                continue;
            }

            let expected_path = case.join("expected.json");
            assert!(
                expected_path.is_file(),
                "{} is missing expected.json",
                case.display()
            );
            let value: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&expected_path).expect("expected.json"),
            )
            .unwrap_or_else(|error| panic!("{}: {error}", expected_path.display()));
            assert!(value.is_object(), "expected.json must be an object");

            let input = case.join("input.oui");
            let chunks = case.join("chunks.json");
            assert!(
                input.is_file() || chunks.is_file(),
                "{} needs input.oui or chunks.json",
                case.display()
            );
            if chunks.is_file() {
                let text = std::fs::read_to_string(&chunks).expect("chunks.json");
                let parsed: serde_json::Value =
                    serde_json::from_str(&text).expect("chunks.json is valid JSON");
                assert!(
                    parsed
                        .as_array()
                        .is_some_and(|chunks| chunks.iter().all(serde_json::Value::is_string)),
                    "{} must be an array of strings",
                    chunks.display()
                );
            }
        }
        total += cases.len();
    }

    assert_eq!(total, TOTAL_CASES, "unexpected total fixture count");
}
