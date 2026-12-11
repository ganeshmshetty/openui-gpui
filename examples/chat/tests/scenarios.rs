//! Scenario validity: every scripted program parses and evaluates without
//! fatal diagnostics, and every edit patch merges cleanly.

use std::sync::Arc;

use openui_gpui::core::runtime::Runtime;
use openui_gpui_chat::{demo, fallback};

fn new_runtime() -> Runtime {
    let library = fallback::library();
    let core = Arc::clone(library.library());
    Runtime::new(core)
}

fn ui_runtime() -> Runtime {
    let library = openui_gpui_ui::default_library().expect("shared UI library builds");
    let core = Arc::clone(library.library());
    Runtime::new(core)
}

fn assert_clean(runtime: &mut Runtime, label: &str) {
    let update = runtime.update();
    let errors = update
        .errors
        .iter()
        .map(|error| format!("{}: {}", error.code.as_str(), error.message))
        .collect::<Vec<_>>();
    assert!(
        update.tree.is_some(),
        "{label}: program produced no renderable tree; diagnostics: {errors:#?}"
    );
    assert!(errors.is_empty(), "{label}: diagnostics: {errors:#?}");
}

#[test]
fn every_scenario_evaluates() {
    for scenario in demo::SCENARIOS {
        let mut runtime = new_runtime();
        runtime.set_source(scenario.source, false);
        assert_clean(&mut runtime, scenario.title);

        for follow_up in scenario.followups {
            let mut follow = new_runtime();
            follow.set_source(follow_up.source, false);
            assert_clean(&mut follow, follow_up.trigger);
        }

        let mut edited = new_runtime();
        edited.set_source(scenario.source, false);
        edited.apply_edit(scenario.edit_patch);
        assert_clean(&mut edited, &format!("{} patch", scenario.title));
    }
}

#[test]
fn offsite_form_payload_produces_a_valid_summary() {
    let state = openui_gpui::Value::from_serde_json(&serde_json::json!({
        "team": "Platform",
        "month": "sep",
        "days": "two",
        "size": [14],
        "diet": { "veg": true, "gf": false }
    }));
    let source = demo::offsite_summary(&state);
    let mut runtime = new_runtime();
    runtime.set_source(&source, false);
    assert_clean(&mut runtime, "offsite summary");
}

#[test]
fn scenario_streaming_matches_batch_at_end() {
    for scenario in demo::SCENARIOS {
        let chunks = demo::split_chunks(scenario.source);
        let mut streamed = new_runtime();
        streamed.set_source("", true);
        for chunk in chunks {
            streamed.push_chunk(&chunk);
        }
        streamed.finish_stream();
        assert_clean(&mut streamed, &format!("{} streamed", scenario.title));

        let mut batch = new_runtime();
        batch.set_source(scenario.source, false);
        assert_eq!(
            streamed.state_snapshot().to_json().to_json_string(),
            batch.state_snapshot().to_json().to_json_string(),
            "{}: streamed state differs from batch",
            scenario.title
        );
    }
}

#[test]
fn every_scenario_matches_the_shared_ui_library() {
    for scenario in demo::SCENARIOS {
        let mut runtime = ui_runtime();
        runtime.set_source(scenario.source, false);
        assert_clean(&mut runtime, &format!("{} (ui library)", scenario.title));
        for follow_up in scenario.followups {
            let mut follow = ui_runtime();
            follow.set_source(follow_up.source, false);
            assert_clean(&mut follow, &format!("{} (ui library)", follow_up.trigger));
        }
        let mut edited = ui_runtime();
        edited.set_source(scenario.source, false);
        edited.apply_edit(scenario.edit_patch);
        assert_clean(
            &mut edited,
            &format!("{} patch (ui library)", scenario.title),
        );
    }
}
