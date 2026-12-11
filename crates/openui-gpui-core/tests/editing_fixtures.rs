//! Editing conformance fixtures: merge input + patch → expected statements.
//!
//! The fixtures assert the merged text's statement list exactly and that the
//! merged program parses without `parse-failed`. Expected `state` for
//! `editing/002` and `editing/003` depends on evaluation, which is a separate
//! module; those keys are not asserted here.

use std::path::{Path, PathBuf};

use openui_gpui_core::OpenUiErrorCode;
use openui_gpui_core::merge::merge_statements;

fn fixtures_root() -> PathBuf {
    if let Some(root) = std::env::var_os("OPENUI_FIXTURES") {
        return PathBuf::from(root);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/1.0")
}

struct EditingCase {
    name: String,
    input: String,
    patch: String,
    statements: Vec<String>,
}

fn editing_cases() -> Vec<EditingCase> {
    let area = fixtures_root().join("editing");
    let mut directories: Vec<PathBuf> = std::fs::read_dir(&area)
        .expect("editing fixture directory")
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();

    directories
        .into_iter()
        .map(|directory| {
            let expected_text =
                std::fs::read_to_string(directory.join("expected.json")).expect("expected.json");
            let expected: serde_json::Value =
                serde_json::from_str(&expected_text).expect("valid expected.json");
            let statements = expected["statements"]
                .as_array()
                .expect("editing cases carry statements")
                .iter()
                .map(|name| {
                    name.as_str()
                        .expect("statement names are strings")
                        .to_owned()
                })
                .collect();
            EditingCase {
                name: directory
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                input: std::fs::read_to_string(directory.join("input.oui")).expect("input.oui"),
                patch: std::fs::read_to_string(directory.join("patch.oui")).expect("patch.oui"),
                statements,
            }
        })
        .collect()
}

#[test]
fn editing_fixtures_merge_and_parse() {
    let cases = editing_cases();
    assert_eq!(cases.len(), 5, "five editing cases");

    for case in cases {
        let result = merge_statements(&case.input, &case.patch);

        assert_eq!(
            result.statements, case.statements,
            "{}: statements read from the merged text",
            case.name
        );

        let parse_failed: Vec<&str> = result
            .program
            .meta
            .errors
            .iter()
            .filter(|error| error.code == OpenUiErrorCode::ParseFailed)
            .map(|error| error.code.as_str())
            .collect();
        assert!(
            parse_failed.is_empty(),
            "{}: merged program must parse without parse-failed: {parse_failed:?}",
            case.name
        );

        // The merged text's statement names must match the parse's effective
        // statement order (duplicates collapse, last definition wins).
        let parsed_names: Vec<String> = result
            .program
            .statements
            .iter()
            .map(|statement| statement.id.to_string())
            .collect();
        assert_eq!(
            parsed_names, case.statements,
            "{}: parsed statement order",
            case.name
        );
    }
}
