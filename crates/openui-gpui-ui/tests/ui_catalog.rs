//! Spec/catalog tests for the layout, content, feedback, and form components.

use openui_gpui_ui::default_library;

fn signature(library: &openui_gpui::OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

#[test]
fn layout_content_feedback_and_form_components_are_registered() {
    let library = default_library().expect("default library builds");
    for name in [
        "Stack",
        "Card",
        "CardHeader",
        "SectionBlock",
        "SectionItem",
        "Separator",
        "Modal",
        "TextContent",
        "MarkDownRenderer",
        "Text",
        "CodeBlock",
        "Callout",
        "TextCallout",
        "Tag",
        "TagBlock",
        "MetricIndicatorInline",
        "MetricIndicatorWithStrikethrough",
        "FollowUpBlock",
        "FollowUpItem",
        "Button",
        "Buttons",
        "Tabs",
        "TabItem",
        "Accordion",
        "AccordionItem",
        "ListBlock",
        "ListItem",
        "Form",
        "FormControl",
        "Input",
        "TextArea",
        "Select",
        "SelectItem",
        "CheckBoxGroup",
        "CheckBoxItem",
        "RadioGroup",
        "RadioItem",
        "SwitchGroup",
        "SwitchItem",
        "Slider",
        "Chips",
        "ChipItem",
        "OptionCards",
        "OptionCard",
    ] {
        assert!(
            library.library().component(name).is_some(),
            "missing component {name}"
        );
        assert!(
            library.renderer(name).is_some(),
            "missing renderer for {name}"
        );
    }
}

#[test]
fn key_signatures_match_the_shared_catalog() {
    let library = default_library().expect("default library builds");

    assert_eq!(
        signature(&library, "Stack"),
        "Stack(children: any[], direction?: \"row\" | \"column\", gap?: \"none\" | \"xs\" | \"s\" | \"m\" | \"l\" | \"xl\" | \"2xl\", align?: \"start\" | \"center\" | \"end\" | \"stretch\" | \"baseline\", justify?: \"start\" | \"center\" | \"end\" | \"between\" | \"around\" | \"evenly\", wrap?: boolean)"
    );
    assert_eq!(
        signature(&library, "Card"),
        "Card(children: any[], variant?: \"card\" | \"sunk\" | \"clear\", direction?: \"row\" | \"column\", gap?: \"none\" | \"xs\" | \"s\" | \"m\" | \"l\" | \"xl\" | \"2xl\", align?: \"start\" | \"center\" | \"end\" | \"stretch\" | \"baseline\", justify?: \"start\" | \"center\" | \"end\" | \"between\" | \"around\" | \"evenly\", wrap?: boolean)"
    );
    assert_eq!(
        signature(&library, "TextContent"),
        "TextContent(text: string, size?: string, variant?: string, sources?: {title: string, url: string}[])"
    );
    assert_eq!(
        signature(&library, "Button"),
        "Button(label: string, action?: action, variant?: \"primary\" | \"secondary\" | \"tertiary\" | \"ghost\" | \"destructive\", type?: \"normal\" | \"destructive\", size?: \"extra-small\" | \"small\" | \"medium\" | \"large\", disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "Form"),
        "Form(name: string, buttons: Buttons, fields?: FormControl[])"
    );
    assert_eq!(
        signature(&library, "Input"),
        "Input(name: string, placeholder?: string, type?: \"text\" | \"email\" | \"password\" | \"number\" | \"url\", rules?: object, value?: $binding<string>, disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "Slider"),
        "Slider(name: string, variant: \"continuous\" | \"discrete\", min: number, max: number, step?: number, defaultValue?: number[], label?: string, rules?: object, value?: $binding<number[]>)"
    );
    assert!(signature(&library, "Tabs").starts_with("Tabs(items: any[]"));
    assert_eq!(
        signature(&library, "Accordion"),
        "Accordion(items: AccordionItem[], children?: any[])"
    );
    assert_eq!(
        signature(&library, "AccordionItem"),
        "AccordionItem(value: string, trigger: string, content: any[], title?: string, children?: any[])"
    );
    assert!(
        signature(&library, "MetricIndicatorInline")
            .starts_with("MetricIndicatorInline(value: string")
    );
    assert!(signature(&library, "FollowUpItem").starts_with("FollowUpItem(label: string"));
}

#[test]
fn required_props_precede_optional_props_everywhere() {
    let library = default_library().expect("default library builds");
    for component in &library.spec().components {
        let mut optional_seen = false;
        for param in &component.params {
            // Defaulted params may precede required ones (upstream zod order).
            let required = param.required && param.default.is_none();
            assert!(
                !(optional_seen && required),
                "{} has required prop {} after an optional prop",
                component.name,
                param.name
            );
            optional_seen |= !param.required;
        }
    }
}

#[test]
fn form_field_refs_resolve() {
    let library = default_library().expect("default library builds");
    let form = library.library().component("Form").expect("Form component");
    let fields = form.param("fields").expect("Form.fields");
    assert!(!fields.bindable);
    assert_eq!(
        fields
            .schema
            .get("items")
            .and_then(|items| items.get("$ref")),
        Some(&openui_gpui::OrderedJson::String(
            "#/$defs/FormControl".to_owned()
        ))
    );

    let form_control = library
        .library()
        .component("FormControl")
        .expect("FormControl component");
    assert!(form_control.param("label").is_some());
    assert!(form_control.param("input").is_some());
    assert!(form_control.param("hint").is_some());
    assert!(form_control.param("required").is_none());
}

#[test]
fn generated_prompt_includes_the_layout_content_and_form_catalog() {
    let prompt = openui_gpui_ui::default_prompt().expect("prompt builds");
    for fragment in [
        "Stack(children: any[]",
        "TextContent(text: string",
        "Button(label: string",
        "Form(name: string",
        "Input(name: string",
        "Tabs(items: any[]",
        "Icon(name: string",
        "IconButton(name: string",
        "InlineHeader(heading: string",
        "ImageGallery(images:",
        "Carousel(children:",
        "DatePicker(name: string",
        "EditableTable(",
        "EntityList(",
        "SnippetCardBlock(",
        "OverviewCardBlock(",
        "ContextCardBlock(",
        "CompositeCardBlock(",
        "VisualCardBlock(",
        "HorizontalBarChart(",
        "RadarChart(",
        "RadialChart(",
        "SingleStackedBarChart(",
        "ScatterChart(",
    ] {
        assert!(prompt.contains(fragment), "prompt missing {fragment:?}");
    }
}

#[test]
fn all_82_general_openui_components_are_registered_and_grouped() {
    let library = default_library().expect("default library builds");
    let expected = [
        "Accordion",
        "AccordionItem",
        "AreaChart",
        "BarChart",
        "BoldText",
        "Button",
        "Buttons",
        "Callout",
        "Card",
        "CardHeader",
        "Carousel",
        "CheckBoxGroup",
        "CheckBoxItem",
        "ChipItem",
        "Chips",
        "CodeBlock",
        "Col",
        "CompositeCardBlock",
        "CompositeCardItem",
        "ContextCardBlock",
        "ContextCardItem",
        "DatePicker",
        "EditableTable",
        "EntityList",
        "Form",
        "FormControl",
        "HorizontalBarChart",
        "Icon",
        "IconButton",
        "IconText",
        "Image",
        "ImageBlock",
        "ImageGallery",
        "ImageText",
        "ImageTextLarge",
        "InlineHeader",
        "Input",
        "Label",
        "LineChart",
        "ListBlock",
        "ListItem",
        "MarkDownRenderer",
        "MetricIndicatorInline",
        "MetricIndicatorWithStrikethrough",
        "Modal",
        "OptionCard",
        "OptionCards",
        "OverviewCardBlock",
        "OverviewCardItem",
        "PieChart",
        "Point",
        "RadarChart",
        "RadialChart",
        "RadioGroup",
        "RadioItem",
        "ScatterChart",
        "ScatterSeries",
        "Select",
        "SelectItem",
        "Separator",
        "Series",
        "SingleStackedBarChart",
        "Slice",
        "Slider",
        "SnippetCardBlock",
        "SnippetCardItem",
        "Stack",
        "Steps",
        "StepsItem",
        "SwitchGroup",
        "SwitchItem",
        "TabItem",
        "Table",
        "Tabs",
        "Tag",
        "TagBlock",
        "Text",
        "TextArea",
        "TextCallout",
        "TextContent",
        "VisualCardBlock",
        "VisualCardItem",
    ];
    assert_eq!(expected.len(), 82);

    let grouped: std::collections::HashSet<&str> = library
        .spec()
        .component_groups
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .flat_map(|group| group.components.iter().map(String::as_str))
        .collect();

    for name in expected {
        assert!(
            library.library().component(name).is_some(),
            "missing component {name}"
        );
        assert!(
            library.renderer(name).is_some(),
            "missing renderer for {name}"
        );
        assert!(
            grouped.contains(name),
            "component {name} is missing from component_groups"
        );
    }
}

#[test]
fn chat_prompt_options_include_card_examples_and_rules() {
    let library = default_library().expect("default library builds");
    let prompt = library.prompt(&openui_gpui_ui::chat_prompt_options(false));
    assert!(prompt.contains("root = Card([header, kpiRow, chartTabs, summary])"));
    assert!(prompt.contains("Never pass \"row\" or \"column\" as the second argument to Card"));
}
