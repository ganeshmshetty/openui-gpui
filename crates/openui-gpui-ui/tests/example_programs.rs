//! Every showcase program under `examples/programs/` parses and evaluates
//! cleanly against the default library.

use openui_gpui::core::eval::Evaluator;
use openui_gpui::core::parse::{ParseOptions, parse_with_options};
use openui_gpui_ui::default_library;

const PROGRAMS: &[(&str, &str)] = &[
    (
        "01-cards-and-buttons.oui",
        include_str!("../../../examples/programs/01-cards-and-buttons.oui"),
    ),
    (
        "02-tabs-and-lists.oui",
        include_str!("../../../examples/programs/02-tabs-and-lists.oui"),
    ),
    (
        "03-form.oui",
        include_str!("../../../examples/programs/03-form.oui"),
    ),
    (
        "04-dashboard.oui",
        include_str!("../../../examples/programs/04-dashboard.oui"),
    ),
];

#[test]
fn showcase_programs_parse_and_evaluate_cleanly() {
    let library = default_library().expect("default library builds");

    for (name, source) in PROGRAMS {
        let program = parse_with_options(
            source,
            &ParseOptions {
                root_component: Some("Card".to_owned()),
                streaming: false,
            },
        );
        assert!(
            program.meta.errors.is_empty(),
            "{name} produced parse errors: {:#?}",
            program.meta.errors
        );

        let mut evaluator = Evaluator::new(library.library(), &program);
        let output = evaluator.evaluate_entry();

        let diagnostics: Vec<String> = output
            .errors
            .iter()
            .map(|error| format!("{}: {}", error.code.as_str(), error.message))
            .collect();
        assert!(
            output.errors.is_empty(),
            "{name} produced diagnostics: {diagnostics:#?}"
        );

        let root = output
            .root
            .unwrap_or_else(|| panic!("{name} evaluated without a root"));
        assert_eq!(root.type_name.as_ref(), "Card", "{name} root is not a Card");
    }
}
