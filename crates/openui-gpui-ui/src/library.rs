//! The standard OpenUI component library.
//!
//! Each module registers its components on a shared [`OpenUiLibraryBuilder`].
//! Components are schema-only (`component_spec`) and read evaluated props
//! directly from the element, so they do not need typed props structs.

use std::sync::Arc;

use openui_gpui::OpenUiLibraryError;
use openui_gpui::library::{OpenUiLibrary, OpenUiLibraryBuilder};

/// Registers every standard component.
pub fn register_all(builder: OpenUiLibraryBuilder) -> OpenUiLibraryBuilder {
    let builder = crate::components::layout::register(builder);
    let builder = crate::components::content::register(builder);
    let builder = crate::components::feedback::register(builder);
    let builder = crate::components::forms::register(builder);
    let builder = crate::components::table::register(builder);
    let builder = crate::components::charts::register(builder);
    let builder = crate::components::media::register(builder);
    let builder = crate::components::icons::register(builder);
    let builder = crate::components::gallery_carousel::register(builder);
    let builder = crate::components::advanced_data::register(builder);
    let builder = crate::components::card_blocks::register(builder);
    let builder = crate::components::advanced_charts::register(builder);
    builder
        .root_name("Card")
        .group(
            "Layout",
            [
                "Stack",
                "Tabs",
                "TabItem",
                "Accordion",
                "AccordionItem",
                "Steps",
                "StepsItem",
                "Carousel",
                "Separator",
                "Modal",
                "SectionBlock",
                "SectionItem",
            ],
            [
                "- For grid-like layouts, use Stack with direction \"row\" and wrap set to true.",
                "- Prefer justify \"start\" (or omit justify) with wrap=true for stable columns instead of uneven gutters.",
                "- Use nested Stacks when you need explicit rows/sections.",
                "- Modal: Modal(\"Title\", [content], $showModal) — $showModal is boolean, X/Escape auto-closes. Put Form with its own buttons inside children.",
                "- Use Tabs for alternative views (chart types, data sections) — no $variable needed.",
            ],
        )
        .group(
            "Content",
            [
                "Card",
                "CardHeader",
                "TextContent",
                "MarkDownRenderer",
                "Callout",
                "TextCallout",
                "Image",
                "ImageBlock",
                "ImageGallery",
                "CodeBlock",
                "InlineHeader",
                "FollowUpBlock",
                "FollowUpItem",
            ],
            [
                "- InlineHeader is a compact heading + description pair for labelling a block (lighter than CardHeader).",
                "- Call Card([children]) (defaults: variant=\"card\", direction=\"column\", gap=\"m\"). Arg 2 of Card is variant (\"card\" | \"sunk\" | \"clear\"), NEVER \"row\" or \"column\" — use Stack for custom direction/gap.",
            ],
        )
        .group(
            "Tables",
            ["Table", "Col", "EditableTable"],
            [
                "- EditableTable lets the user edit cells inline. Give it a unique name, columns of { type, key, header } with type one of text | number | date-single | select | url (select also needs options: [{ value, label }]).",
                "- data is an array of { id, values } rows where values are ordered positionally to match columns. Edited data is submitted when the user clicks Save Changes.",
                "- Table is COLUMN-oriented: Table([Col(\"Label\", dataArray), Col(\"Count\", countArray, \"number\")]).",
            ],
        )
        .group(
            "Charts (2D)",
            [
                "BarChart",
                "LineChart",
                "AreaChart",
                "RadarChart",
                "HorizontalBarChart",
                "Series",
            ],
            [
                "- Charts accept column arrays: LineChart(labels, [Series(\"Name\", values)]).",
                "- Use Cards to wrap charts with CardHeader for titled sections.",
            ],
        )
        .group(
            "Charts (1D)",
            ["PieChart", "RadialChart", "SingleStackedBarChart", "Slice"],
            ["- PieChart, RadialChart, and SingleStackedBarChart need numeric values aligned with labels."],
        )
        .group(
            "Charts (Scatter)",
            ["ScatterChart", "ScatterSeries", "Point"],
            ["- Pass ScatterSeries(name, [Point(x, y, z?)]) datasets to ScatterChart."],
        )
        .group(
            "Forms",
            [
                "Form",
                "FormControl",
                "Label",
                "Input",
                "TextArea",
                "Select",
                "SelectItem",
                "DatePicker",
                "Slider",
                "CheckBoxGroup",
                "CheckBoxItem",
                "RadioGroup",
                "RadioItem",
                "SwitchGroup",
                "SwitchItem",
                "Chips",
                "ChipItem",
                "OptionCards",
                "OptionCard",
            ],
            [
                "- Chips: compact single/multiple selection pills. Use ChipItem references for each option.",
                "- OptionCards: larger selectable cards with title, subtitle and an optional Icon or Image on top. Use OptionCard references for each option.",
                "- Define EACH FormControl as its own reference — do NOT inline all controls in one array.",
                "- NEVER nest Form inside Form; always pass a Buttons(...) reference as the second Form argument.",
            ],
        )
        .group(
            "Buttons",
            ["Button", "Buttons", "IconButton"],
            ["- Icon renders a lucide icon by kebab-case name; it is also used as the icon of IconButton, IconText, ChipItem and OptionCard."],
        )
        .group(
            "Data Display",
            ["TagBlock", "Tag", "Icon", "EntityList", "ListBlock", "ListItem"],
            [
                "- EntityList is a compact two-column list of { left, right } rows (e.g. name / value). size='default' also supports a header and footer row; size='small' does not.",
                "- ListBlock is a numbered or image list of ListItem references. An action on ListItem is optional.",
            ],
        )
        .group(
            "Cards",
            [
                "SnippetCardBlock",
                "SnippetCardItem",
                "OverviewCardBlock",
                "OverviewCardItem",
                "ContextCardBlock",
                "ContextCardItem",
                "CompositeCardBlock",
                "CompositeCardItem",
                "VisualCardBlock",
                "VisualCardItem",
                "Text",
                "BoldText",
                "IconText",
                "ImageText",
                "ImageTextLarge",
                "MetricIndicatorInline",
                "MetricIndicatorWithStrikethrough",
            ],
            [
                "- Card blocks lay out 2+ items in a responsive grid (or carousel where supported). Every item in a block must have the same structure.",
                "- SnippetCardItem: small card with lhs (IconText | ImageText) and optional rhs (Text | BoldText) — good for key/value facts.",
                "- OverviewCardItem: small card with top (IconText | ImageText | Text) and optional bottom MetricIndicatorInline — good for KPIs.",
                "- ContextCardItem: medium card with a title (string or Tag), body text and optional background image — good for summaries.",
                "- CompositeCardItem: rich card with header, body array (Text, BoldText, MetricIndicatorInline, IconText, Image, charts, ListBlock, TagBlock, EntityList) and footer (price + Button) — good for products/offers.",
                "- VisualCardItem: image-first card with a BoldText body and optional Tag.",
                "- Text / BoldText / IconText / ImageText / ImageTextLarge / MetricIndicator* are the inline building blocks used inside card items.",
            ],
        )
}

/// Builds the ready-to-use OpenUI component library.
pub fn default_library() -> Result<Arc<OpenUiLibrary>, OpenUiLibraryError> {
    register_all(
        OpenUiLibrary::builder()
            .id("openui")
            .version(env!("CARGO_PKG_VERSION")),
    )
    .build()
}

/// The chat-oriented library. It shares the standard components today; the
/// chat-specific root/group notes are added on top in later revisions.
pub fn chat_library() -> Result<Arc<OpenUiLibrary>, OpenUiLibraryError> {
    default_library()
}

/// Curated prompt options for chat hosts, aligned with upstream
/// `openuiChatPromptOptions` (`examples` and `additionalRules`) using `Card`
/// as the root container.
pub fn chat_prompt_options(edit_mode: bool) -> openui_gpui::core::prompt::PromptOptions {
    openui_gpui::core::prompt::PromptOptions {
        edit_mode: Some(edit_mode),
        examples: vec![
            r#"Example 1 — Charts and insights summary:

root = Card([header, kpiRow, chartTabs, summary])
header = CardHeader("Framework Comparison", "Rendering speed and memory footprint")
kpiRow = SnippetCardBlock([kpi1, kpi2], "grid", true)
kpi1 = SnippetCardItem("latency", kpi1lhs, kpi1rhs)
kpi1lhs = IconText(Icon("zap", "weather"), "neutral", "m", "Frame Time", "P95 render", false, "horizontal")
kpi1rhs = BoldText("number", "2.4 ms", "-38%", "metric")
kpi2 = SnippetCardItem("memory", kpi2lhs, kpi2rhs)
kpi2lhs = IconText(Icon("cpu", "devices"), "neutral", "m", "Memory", "Idle RSS", false, "horizontal")
kpi2rhs = BoldText("number", "42 MB", "-62%", "metric")
chartTabs = Tabs([tabBar, tabRadar])
tabBar = TabItem("bar", "Bar", [BarChart(frameworks, [Series("FPS", [120, 60])], "grouped", "Framework", "FPS")])
tabRadar = TabItem("radar", "Radar", [RadarChart(["Speed", "Memory", "DX", "Ecosystem"], [Series("GPUI", [95, 92, 78, 65]), Series("WebView", [62, 54, 88, 94])])])
frameworks = ["GPUI", "WebView"]
summary = TextCallout("info", "Insights Summary", "The **Bar Chart** highlights native rendering throughput while the **Radar Chart** balances speed and ecosystem depth.")"#
                .to_owned(),
            r#"Example 2 — Table and form:

root = Card([title, tbl, form])
title = CardHeader("Team Directory", "Active contributors")
tbl = Table([Col("Name", names), Col("Commits", commits, "number")])
names = ["Alice", "Bob"]
commits = [42, 31]
form = Form("feedback", btns, [nameField])
nameField = FormControl("Name", Input("name", "Your name", "text", { required: true }))
btns = Buttons([Button("Submit", @ToAssistant("Submit feedback"), "primary")])"#
                .to_owned(),
        ],
        additional_rules: vec![
            "Use Card([children]) as the root container; it already defaults to variant=\"card\", direction=\"column\", and gap=\"m\". Never pass \"row\" or \"column\" as the second argument to Card — the second argument is variant (\"card\" | \"sunk\" | \"clear\"). Use Stack([children], \"row\" | \"column\", gap) for inner flex layouts."
                .to_owned(),
            "For grid-like layouts, use Stack with direction \"row\" and wrap=true."
                .to_owned(),
            "For forms, define one FormControl reference per field and pass a Buttons(...) reference as the second Form argument: Form(name, buttons, fields)."
                .to_owned(),
            "Card blocks (SnippetCardBlock, OverviewCardBlock, ContextCardBlock, CompositeCardBlock, VisualCardBlock) need at least 2 items with matching structure."
                .to_owned(),
            "Text / BoldText / IconText / ImageText / ImageTextLarge / MetricIndicator* are inline building blocks used INSIDE card items, not directly inside Card or Stack."
                .to_owned(),
            "Always pass a category to Icon (e.g. Icon(\"rocket\", \"tools\")) for topical fallback."
                .to_owned(),
            "For TagBlock, pass an array of strings or Tag elements first and optional size second: TagBlock([\"a\", \"b\"], \"sm\") or TagBlock([Tag(...)], \"sm\")."
                .to_owned(),
        ],
        ..Default::default()
    }
}

/// Builds the library and its deterministic system prompt.
pub fn default_prompt() -> Result<String, OpenUiLibraryError> {
    let library = default_library()?;
    Ok(library.prompt(&openui_gpui::core::prompt::PromptOptions::default()))
}
