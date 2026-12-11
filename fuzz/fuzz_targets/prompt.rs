#![no_main]

//! System-prompt determinism. The fuzzer toggles the boolean option axes and
//! optionally installs a fixed tool descriptor, then asserts that generation is
//! byte-identical across calls, contains no carriage returns, and does not add
//! a trailing newline (both are stable prompt invariants).

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use openui_gpui_core::library::Library;
use openui_gpui_core::prompt::{PromptOptions, ToolDescriptor, generate_system_prompt};

const FIXTURE_LIBRARY: &str = include_str!("../../tests/fixtures/1.0/library.json");

fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| Library::from_json(FIXTURE_LIBRARY).expect("fixture library"))
}

fuzz_target!(|data: &[u8]| {
    let flags = data.first().copied().unwrap_or(0);
    let mut options = PromptOptions::default();
    options.edit_mode = Some(flags & 1 != 0);
    options.inline_mode = Some(flags & 2 != 0);
    options.tool_calls = Some(flags & 4 != 0);
    options.bindings = Some(flags & 8 != 0);
    options.builtin_functions = Some(flags & 16 != 0);
    if flags & 32 != 0 {
        options.tools = Some(vec![ToolDescriptor::Name("lookup".to_owned())]);
    }
    if flags & 64 != 0 {
        options.examples = vec!["root = Stack([])".to_owned()];
        options.tool_examples = vec!["q = Query(\"lookup\", {})".to_owned()];
    }
    if flags & 128 != 0 {
        options.additional_rules = vec!["Prefer Stack over Card.".to_owned()];
    }

    let prompt = generate_system_prompt(library(), &options);
    let again = generate_system_prompt(library(), &options);
    assert_eq!(prompt, again, "prompt generation is not deterministic");
    assert_eq!(prompt, library().prompt(&options));
    assert!(!prompt.contains('\r'), "prompt contains a carriage return");
    assert!(!prompt.ends_with('\n'), "prompt gained a trailing newline");
});
