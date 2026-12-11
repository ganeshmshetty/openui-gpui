//! Fixture-level parser tests.

mod support;

use openui_gpui_core::parse::{EntryKind, ParseOptions, parse_with_options};
use openui_gpui_core::stream::StreamParser;

fn options() -> ParseOptions {
    ParseOptions {
        root_component: Some("Stack".to_owned()),
        streaming: false,
    }
}

fn assert_same_result(
    left: &openui_gpui_core::parse::ParseResult,
    right: &openui_gpui_core::parse::ParseResult,
) {
    assert_eq!(left.entry, right.entry);
    assert_eq!(left.meta.incomplete, right.meta.incomplete);
    assert_eq!(left.meta.unresolved, right.meta.unresolved);
    assert_eq!(left.meta.orphans, right.meta.orphans);
    assert_eq!(left.statements.len(), right.statements.len());
    assert_eq!(
        left.statements
            .iter()
            .map(|statement| statement.id.to_string())
            .collect::<Vec<_>>(),
        right
            .statements
            .iter()
            .map(|statement| statement.id.to_string())
            .collect::<Vec<_>>()
    );
}

#[test]
fn every_program_parses_and_matches_incomplete() {
    for area in [
        "grammar",
        "evaluation",
        "state",
        "actions",
        "errors",
        "entry",
        "editing",
    ] {
        for case in support::cases(area) {
            let Some(expected) = case.expected() else {
                continue;
            };
            let Some(input) = case.input() else {
                continue;
            };
            let result = parse_with_options(&input, &options());
            if let Some(incomplete) = expected
                .get("incomplete")
                .and_then(serde_json::Value::as_bool)
            {
                assert_eq!(
                    result.meta.incomplete, incomplete,
                    "{}/{} incomplete",
                    case.area, case.name
                );
            }
            assert!(
                !result.meta.errors.iter().any(|error| {
                    matches!(
                        error.code,
                        openui_gpui_core::OpenUiErrorCode::ParseFailed
                            | openui_gpui_core::OpenUiErrorCode::ParseException
                    )
                }),
                "{}/{} should not fail to parse: {:?}",
                case.area,
                case.name,
                result.meta.errors
            );
            if area != "editing" {
                let unresolved: Vec<String> = result.meta.unresolved.iter().cloned().collect();
                support::compare_name_sets(&unresolved, &expected["unresolved"]).unwrap_or_else(
                    |error| panic!("{}/{} unresolved: {error}", case.area, case.name),
                );
                let orphans: Vec<String> = result.meta.orphans.iter().cloned().collect();
                support::compare_name_sets(&orphans, &expected["orphans"])
                    .unwrap_or_else(|error| panic!("{}/{} orphans: {error}", case.area, case.name));
                assert!(
                    result.entry.kind != EntryKind::Missing
                        || expected
                            .get("errors")
                            .and_then(serde_json::Value::as_array)
                            .is_some_and(|errors| errors
                                .iter()
                                .any(|error| error["code"] == "no-root")),
                    "{}/{} unexpectedly has no entry",
                    case.area,
                    case.name
                );
            }
        }
    }
}

#[test]
fn streaming_cases_match_batch_after_finish() {
    for case in support::cases("streaming") {
        let Some(chunks) = case.chunks() else {
            continue;
        };
        let joined = chunks.concat();
        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: Some("Stack".to_owned()),
            streaming: true,
        });
        for chunk in &chunks {
            parser.push(chunk);
        }
        let streamed = parser.finish().clone();
        let batch = parse_with_options(&joined, &options());
        assert_eq!(
            streamed.meta.incomplete, batch.meta.incomplete,
            "streaming/{} incomplete",
            case.name
        );
        assert_same_result(&streamed, &batch);
    }
}

#[test]
fn every_streaming_chunk_is_feedable_character_by_character() {
    for case in support::cases("streaming") {
        let Some(chunks) = case.chunks() else {
            continue;
        };
        let joined = chunks.concat();
        let mut parser = StreamParser::with_options(ParseOptions {
            root_component: Some("Stack".to_owned()),
            streaming: true,
        });
        for character in joined.chars() {
            parser.push(&character.to_string());
        }
        let streamed = parser.finish().clone();
        let batch = parse_with_options(&joined, &options());
        assert_same_result(&streamed, &batch);
    }
}
