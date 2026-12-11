//! Positional signatures for the common OpenUI components.

use openui_gpui_ui::default_library;

fn signature(library: &openui_gpui::OpenUiLibrary, name: &str) -> String {
    library
        .library()
        .component(name)
        .map(|component| component.signature.clone())
        .unwrap_or_default()
}

#[test]
fn common_component_signatures_match_the_reference_order() {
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
        signature(&library, "CardHeader"),
        "CardHeader(title?: string, subtitle?: string, variant?: \"default\" | \"small\")"
    );
    assert_eq!(
        signature(&library, "TextContent"),
        "TextContent(text: string, size?: string, variant?: string, sources?: {title: string, url: string}[])"
    );
    assert_eq!(
        signature(&library, "Text"),
        "Text(variant?: \"text\" | \"number\", value: string, subtext?: string, subtextVariant?: \"text\" | \"number\" | \"metric\", size?: \"xs\" | \"sm\" | \"md\" | \"lg\", text?: string)"
    );
    assert_eq!(
        signature(&library, "CodeBlock"),
        "CodeBlock(language: string, codeString: string, code?: string)"
    );
    assert_eq!(
        signature(&library, "Form"),
        "Form(name: string, buttons: Buttons, fields?: FormControl[])"
    );
    assert_eq!(
        signature(&library, "FormControl"),
        "FormControl(label: string, input: any, hint?: string)"
    );
    assert_eq!(
        signature(&library, "Input"),
        "Input(name: string, placeholder?: string, type?: \"text\" | \"email\" | \"password\" | \"number\" | \"url\", rules?: object, value?: $binding<string>, disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "Select"),
        "Select(name: string, items: SelectItem[], placeholder?: string, rules?: object, value?: $binding<string>, size?: \"small\" | \"medium\" | \"large\")"
    );
    assert_eq!(
        signature(&library, "SelectItem"),
        "SelectItem(value: string, label: string)"
    );
    assert_eq!(
        signature(&library, "Button"),
        "Button(label: string, action?: action, variant?: \"primary\" | \"secondary\" | \"tertiary\" | \"ghost\" | \"destructive\", type?: \"normal\" | \"destructive\", size?: \"extra-small\" | \"small\" | \"medium\" | \"large\", disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "Buttons"),
        "Buttons(buttons: any[], direction?: \"row\" | \"column\")"
    );
    assert_eq!(
        signature(&library, "Tabs"),
        "Tabs(items: any[], variant?: \"clear\" | \"pill\")"
    );
    assert_eq!(
        signature(&library, "TabItem"),
        "TabItem(value: string, trigger: string, content: any[])"
    );
    assert_eq!(
        signature(&library, "Table"),
        "Table(columns: Col[], rows?: any[], striped?: boolean, hover?: boolean, sortable?: boolean)"
    );
    assert_eq!(
        signature(&library, "Col"),
        "Col(label: string, data: any[], type?: \"string\" | \"number\" | \"action\")"
    );
    assert_eq!(
        signature(&library, "CheckBoxItem"),
        "CheckBoxItem(label: string, description: string, name: string, defaultChecked?: boolean, value?: string)"
    );
    assert_eq!(
        signature(&library, "ChipItem"),
        "ChipItem(value: string, label: string, icon?: Icon, disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "OptionCard"),
        "OptionCard(value: string, title: string, subtitle?: string, topContent?: Icon | Image, disabled?: boolean)"
    );
    assert_eq!(
        signature(&library, "OptionCards"),
        "OptionCards(name: string, type?: \"single\" | \"multiple\", items?: any[], rules?: object, defaultValue?: string | string[], children?: any[], value?: $binding<value>)"
    );
    assert_eq!(
        signature(&library, "SwitchGroup"),
        "SwitchGroup(name: string, items?: any[], variant?: \"clear\" | \"card\" | \"sunk\", value?: $binding<value>, rules?: object, children?: any[])"
    );
    assert_eq!(
        signature(&library, "Slider"),
        "Slider(name: string, variant: \"continuous\" | \"discrete\", min: number, max: number, step?: number, defaultValue?: number[], label?: string, rules?: object, value?: $binding<number[]>)"
    );
    assert_eq!(
        signature(&library, "ListBlock"),
        "ListBlock(items: any[], variant?: \"number\" | \"image\", size?: \"default\" | \"small\")"
    );
    assert_eq!(
        signature(&library, "ListItem"),
        "ListItem(title: string, subtitle?: string, image?: object, actionLabel?: string, action?: action, label?: string, description?: string)"
    );
    assert_eq!(
        signature(&library, "SectionBlock"),
        "SectionBlock(sections: SectionItem[], isFoldable?: boolean)"
    );
    assert_eq!(
        signature(&library, "SectionItem"),
        "SectionItem(value: string, trigger: string, content: any[])"
    );
    assert_eq!(
        signature(&library, "Accordion"),
        "Accordion(items: AccordionItem[], children?: any[])"
    );
    assert_eq!(
        signature(&library, "AccordionItem"),
        "AccordionItem(value: string, trigger: string, content: any[], title?: string, children?: any[])"
    );
    // Upstream Modal order is `title, open?, children, size?`. Core validation
    // (`RequiredAfterOptional`) forbids an optional prop before a required one,
    // so `children` must precede `open` here. Do not "fix" this without changing
    // that core invariant first.
    assert_eq!(
        signature(&library, "Modal"),
        "Modal(title: string, children: any[], open?: $binding<boolean>, size?: \"sm\" | \"md\" | \"lg\")"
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
}
