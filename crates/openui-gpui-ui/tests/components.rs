//! Spec validation and table data-model tests for the data-display components.

use std::sync::Arc;

use indexmap::IndexMap;
use openui_gpui::core::eval::Evaluator;
use openui_gpui::core::parse::{ParseOptions, parse_with_options};
use openui_gpui::{ElementNode, OpenUiLibrary, PropMap, Value};
use openui_gpui_ui::components::table::{
    TableColumn, cell_text, column_is_numeric, parse_formatted_number, sort_row_order,
    table_columns,
};
use openui_gpui_ui::components::{charts, layout, media, table};

fn component_library() -> Arc<OpenUiLibrary> {
    let builder = OpenUiLibrary::builder().id("components-test");
    let builder = layout::register(builder);
    let builder = table::register(builder);
    let builder = charts::register(builder);
    let builder = media::register(builder);
    builder.build().expect("component specs build")
}

fn signature(library: &OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

fn props(entries: Vec<(&str, Value)>) -> PropMap {
    entries
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect::<IndexMap<_, _>>()
}

fn col(label: &str, cells: Vec<Value>) -> Value {
    Value::Element(Arc::new(ElementNode::new(
        "Col",
        props(vec![
            ("label", Value::string(label)),
            ("data", Value::array(cells)),
        ]),
    )))
}

#[test]
fn registered_specs_validate_and_match_the_openui_signatures() {
    let library = component_library();
    let names = library.component_names();
    for expected in [
        "Table",
        "Col",
        "BarChart",
        "LineChart",
        "AreaChart",
        "PieChart",
        "Series",
        "Slice",
        "Point",
        "ImageBlock",
        "Image",
        "Steps",
        "StepsItem",
        "Separator",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing {expected}"
        );
    }

    assert_eq!(
        signature(&library, "Table"),
        "Table(columns: Col[], rows?: any[], striped?: boolean, hover?: boolean, sortable?: boolean)"
    );
    assert_eq!(
        signature(&library, "Col"),
        "Col(label: string, data: any[], type?: \"string\" | \"number\" | \"action\")"
    );
    assert_eq!(
        signature(&library, "BarChart"),
        "BarChart(labels: string[], series: Series[], variant?: \"grouped\" | \"stacked\", xLabel?: string, yLabel?: string, height?: number, referenceLine?: number)"
    );
    assert_eq!(
        signature(&library, "LineChart"),
        "LineChart(labels: string[], series: Series[], variant?: \"linear\" | \"natural\" | \"step\", xLabel?: string, yLabel?: string, height?: number, referenceLine?: number)"
    );
    assert_eq!(
        signature(&library, "PieChart"),
        "PieChart(labels: string[], values: number[], variant?: \"pie\" | \"donut\", appearance?: \"circular\" | \"semiCircular\")"
    );
    assert_eq!(
        signature(&library, "Series"),
        "Series(category: string, values: (number | null)[], name?: string)"
    );
    assert_eq!(
        signature(&library, "Image"),
        "Image(alt: string, src?: string, width?: number, height?: number)"
    );
    assert_eq!(
        signature(&library, "ImageBlock"),
        "ImageBlock(src: string, alt?: string, width?: number, height?: number)"
    );
}

fn evaluate_root(library: &Arc<OpenUiLibrary>, source: &str) -> Arc<ElementNode> {
    let program = parse_with_options(
        source,
        &ParseOptions {
            root_component: None,
            streaming: false,
        },
    );
    assert!(
        program.meta.errors.is_empty(),
        "parse errors: {:#?}",
        program.meta.errors
    );
    let mut evaluator = Evaluator::new(library.library(), &program);
    let output = evaluator.evaluate_entry();
    assert!(
        output.errors.is_empty(),
        "evaluation errors: {:#?}",
        output.errors
    );
    output.root.expect("evaluated root")
}

#[test]
fn text_positional_args_follow_the_upstream_order() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let root = evaluate_root(
        &library,
        r#"root = Text("number", "$4.82M", "+8.1%", "metric")"#,
    );
    assert_eq!(root.type_name.as_ref(), "Text");
    assert_eq!(
        root.props.get("variant").and_then(Value::as_str),
        Some("number")
    );
    assert_eq!(
        root.props.get("value").and_then(Value::as_str),
        Some("$4.82M")
    );
    assert_eq!(
        root.props.get("subtext").and_then(Value::as_str),
        Some("+8.1%")
    );
    assert_eq!(
        root.props.get("subtextVariant").and_then(Value::as_str),
        Some("metric")
    );
    assert!(
        root.props.get("text").is_none(),
        "positional text must not fill the legacy alias"
    );
}

#[test]
fn codeblock_positional_args_are_language_then_code_string() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let root = evaluate_root(&library, r#"root = CodeBlock("rust", "let x = 1;")"#);
    assert_eq!(
        root.props.get("language").and_then(Value::as_str),
        Some("rust")
    );
    assert_eq!(
        root.props.get("codeString").and_then(Value::as_str),
        Some("let x = 1;")
    );
    assert!(root.props.get("code").is_none());
}

#[test]
fn barchart_series_accepts_the_upstream_category_field() {
    let library = component_library();
    let root = evaluate_root(
        &library,
        r#"root = BarChart(["Q1", "Q2"], [Series("Revenue", [1, 2])])"#,
    );
    assert_eq!(root.type_name.as_ref(), "BarChart");
    let series = root
        .props
        .get("series")
        .and_then(Value::as_array)
        .expect("series array");
    let category = series[0]
        .as_element()
        .and_then(|element| element.props.get("category"))
        .and_then(Value::as_str);
    assert_eq!(category, Some("Revenue"));
}

#[test]
fn default_library_constructs_with_every_standard_component() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    assert!(library.renderer("Table").is_some());
    assert!(library.renderer("BarChart").is_some());
}

#[test]
fn upstream_section_list_modal_and_accordion_programs_parse_and_evaluate() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let programs: &[(&str, &str)] = &[
        (
            "SectionBlock",
            r#"root = SectionBlock([SectionItem("s1", "One", [TextContent("Body")]), SectionItem("s2", "Two", [TextContent("More")])])"#,
        ),
        (
            "ListBlock",
            r#"root = ListBlock([ListItem("Title", "Subtitle", { src: "https://example.com/a.png", alt: "A" })], "image")"#,
        ),
        (
            "Modal",
            r#"root = Modal("Dialog", [TextContent("Inside")], true)"#,
        ),
        (
            "Accordion",
            r#"root = Accordion([AccordionItem("a1", "First", [TextContent("Body")])])"#,
        ),
    ];

    for (name, source) in programs {
        let program = parse_with_options(
            source,
            &ParseOptions {
                root_component: None,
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
        assert_eq!(root.type_name.as_ref(), *name);
    }
}

#[test]
fn upstream_form_ordering_and_value_shapes_parse_and_evaluate() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let programs: &[(&str, &str)] = &[
        (
            "CheckBoxItem",
            r#"root = CheckBoxItem("Fast", "Fast mode", "fast", true)"#,
        ),
        ("ChipItem", r#"root = ChipItem("s", "Small")"#),
        (
            "OptionCard",
            r#"root = OptionCard("pro", "Pro", "For teams")"#,
        ),
        (
            "OptionCards",
            "root = OptionCards(\"tier\", \"single\", [card], {}, \"pro\")\ncard = OptionCard(\"pro\", \"Pro\")",
        ),
        (
            "SwitchGroup",
            "root = SwitchGroup(\"prefs\", [item], \"card\")\nitem = SwitchItem(\"email\", \"Email\")",
        ),
        (
            "Slider",
            r#"root = Slider("budget", "continuous", 0, 100, 5, [40], "Budget")"#,
        ),
        (
            "Form",
            "root = Form(\"demo\", buttons, [field])\nbuttons = Buttons([Button(\"Send\")])\nfield = FormControl(\"Name\", Input(\"name\"))",
        ),
        ("Col", r#"root = Col("Channel", ["Direct"], "string")"#),
    ];

    for (name, source) in programs {
        let program = parse_with_options(
            source,
            &ParseOptions {
                root_component: None,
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
        assert_eq!(root.type_name.as_ref(), *name);
    }
}

#[test]
fn list_item_keeps_legacy_label_and_description_aliases() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let list_item = library
        .library()
        .component("ListItem")
        .expect("ListItem component");
    assert!(list_item.param("title").expect("title").required);
    assert!(list_item.param("subtitle").is_some());
    assert!(list_item.param("image").is_some());
    assert!(list_item.param("label").is_some());
    assert!(list_item.param("description").is_some());
}

#[test]
fn table_columns_read_col_elements_and_plain_objects() {
    let element = ElementNode::new(
        "Table",
        props(vec![(
            "columns",
            Value::array(vec![
                col("Name", vec![Value::string("Ada"), Value::string("Grace")]),
                Value::Object(Arc::new(IndexMap::from([
                    ("label".to_owned(), Value::string("Score")),
                    (
                        "data".to_owned(),
                        Value::array(vec![Value::Number(10.0), Value::Null]),
                    ),
                ]))),
            ]),
        )]),
    );

    let columns = table_columns(&element);
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[0].label.as_ref(), "Name");
    assert_eq!(columns[1].label.as_ref(), "Score");
    assert_eq!(columns[0].cells.len(), 2);
    assert_eq!(columns[1].cells.len(), 2);
}

#[test]
fn table_rows_fallback_builds_column_data() {
    let element = ElementNode::new(
        "Table",
        props(vec![
            (
                "columns",
                Value::array(vec![Value::string("Name"), Value::string("Score")]),
            ),
            (
                "rows",
                Value::array(vec![
                    Value::array(vec![Value::string("Ada"), Value::Number(10.0)]),
                    Value::array(vec![Value::string("Grace"), Value::Number(20.0)]),
                ]),
            ),
        ]),
    );

    let columns = table_columns(&element);
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[0].cells.len(), 2);
    assert_eq!(cell_text(&columns[0].cells[0]).as_deref(), Some("Ada"));
    assert_eq!(cell_text(&columns[1].cells[1]).as_deref(), Some("20"));
}

#[test]
fn cell_text_is_compact_and_tolerates_nested_values() {
    assert_eq!(cell_text(&Value::Null), None);
    assert_eq!(cell_text(&Value::Undefined), None);
    assert_eq!(cell_text(&Value::Bool(true)).as_deref(), Some("true"));
    assert_eq!(cell_text(&Value::Number(1.5)).as_deref(), Some("1.5"));
    assert_eq!(
        cell_text(&Value::Object(Arc::new(IndexMap::from([(
            "a".to_owned(),
            Value::Number(1.0)
        )]))))
        .as_deref(),
        Some(r#"{"a":1}"#)
    );
    let nested = Value::Element(Arc::new(ElementNode::new("Tag", PropMap::new())));
    assert_eq!(cell_text(&nested), None);
}

#[test]
fn numeric_columns_right_align_and_nulls_do_not_disqualify() {
    let numeric = TableColumn::new(
        "n",
        vec![Value::Number(1.0), Value::Null, Value::Number(2.5)],
    );
    let mixed = TableColumn::new("m", vec![Value::Number(1.0), Value::string("two")]);
    assert!(column_is_numeric(&numeric));
    assert!(!column_is_numeric(&mixed));
}

#[test]
fn sorting_is_typed_stable_and_puts_missing_values_last() {
    let columns = vec![
        TableColumn::new(
            "name",
            vec![
                Value::string("beta"),
                Value::string("Alpha"),
                Value::Null,
                Value::string("gamma"),
            ],
        ),
        TableColumn::new(
            "score",
            vec![
                Value::Number(2.0),
                Value::Number(10.0),
                Value::Number(1.0),
                Value::Null,
            ],
        ),
    ];

    assert_eq!(sort_row_order(&columns, None), vec![0, 1, 2, 3]);
    assert_eq!(
        sort_row_order(&columns, Some((0, true))),
        vec![1, 0, 3, 2],
        "case-insensitive ascending, null last"
    );
    assert_eq!(
        sort_row_order(&columns, Some((0, false))),
        vec![3, 0, 1, 2],
        "descending, null last"
    );
    assert_eq!(
        sort_row_order(&columns, Some((1, true))),
        vec![2, 0, 1, 3],
        "numeric ordering, null last"
    );
}

#[test]
fn parse_formatted_number_handles_currency_percent_commas_and_suffixes() {
    assert_eq!(parse_formatted_number("$1,250.50"), Some(1250.5));
    assert_eq!(parse_formatted_number("-$400"), Some(-400.0));
    assert_eq!(parse_formatted_number("+12.5%"), Some(12.5));
    assert_eq!(parse_formatted_number("2.5K"), Some(2_500.0));
    assert_eq!(parse_formatted_number("1.2M"), Some(1_200_000.0));
    assert_eq!(parse_formatted_number("3B"), Some(3_000_000_000.0));
    assert_eq!(parse_formatted_number("not-a-number"), None);
    assert_eq!(parse_formatted_number(""), None);
}

#[test]
fn formatted_numeric_strings_sort_numerically_and_col_type_overrides_alignment() {
    let columns = vec![
        TableColumn::with_kind(
            "revenue",
            vec![
                Value::string("$1,200"),
                Value::string("$400"),
                Value::string("$2.5K"),
            ],
            Some("number".to_owned()),
        ),
        TableColumn::with_kind(
            "code",
            vec![Value::Number(101.0), Value::Number(202.0)],
            Some("string".to_owned()),
        ),
    ];
    assert!(column_is_numeric(&columns[0]));
    assert!(!column_is_numeric(&columns[1]));
    assert_eq!(sort_row_order(&columns, Some((0, true))), vec![1, 0, 2]);
}

#[test]
fn default_library_has_no_duplicate_groups() {
    let library = openui_gpui_ui::default_library().expect("default library builds");
    let groups = library.spec().component_groups.as_deref().unwrap_or(&[]);
    let mut seen = std::collections::HashSet::new();
    for group in groups {
        assert!(
            seen.insert(group.name.as_str()),
            "duplicate group registered: {}",
            group.name
        );
    }
}
