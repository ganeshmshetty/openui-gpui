#![allow(dead_code)]

//! Integration tests for the typed derive macros and library assembly.

use std::collections::HashMap;
use std::sync::Arc;

use indexmap::IndexMap;

use openui_gpui::core::prompt::PromptOptions;
use openui_gpui::core::types::{ActionPlan, ActionStep};
use openui_gpui::typed::{
    ChoiceSpec, ComponentSpec, DecodeError, Defs, ModelSpec, OpenUiActionPlan, OpenUiActionSchema,
    OpenUiBinding, OpenUiChildren, OpenUiChoiceSchema, OpenUiComponentSchema, OpenUiFunction,
    OpenUiFunctionSchema, OpenUiModelSchema, OpenUiPropType, OpenUiRules, OpenUiToolSchema,
    OpenUiValue, TypedLibrary,
};
use openui_gpui::{
    Library, OpenUIAction, OpenUIChoice, OpenUIComponent, OpenUIFunction, OpenUIModel, OpenUITool,
    OrderedJson, PropMap, Value,
};

#[derive(OpenUIChoice, Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Open,
    #[openui(rename = "in-progress")]
    InProgress,
    Closed,
}

#[derive(OpenUIChoice, Clone, Copy, Debug, PartialEq, Eq)]
#[openui(integer)]
enum Priority {
    Low = 1,
    High = 3,
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
/// One data series.
struct Series {
    /// Series label.
    name: String,
    values: Vec<f64>,
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
#[openui(inline)]
/// An image reference.
struct ImageRef {
    src: String,
    alt: Option<String>,
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
/// A leading item.
enum Leading {
    Text(String),
    Image(ImageRef),
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
/// A tree node.
struct TreeNode {
    label: String,
    children: Vec<TreeNode>,
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
#[openui(name = "Node")]
enum Node {
    Leaf(String),
    Branch(Vec<Node>),
}

#[derive(OpenUIComponent)]
/// A status filter.
struct StatusFilter {
    #[openui(default = Status::Open)]
    status: Status,
}

#[derive(OpenUIModel, Clone, Debug, PartialEq)]
/// A placement.
struct Placement {
    x: f64,
    y: f64,
}

#[derive(OpenUIAction, Clone, Debug, PartialEq)]
/// Archive a card.
struct ArchiveCard {
    /// Card id.
    id: String,
}

#[derive(OpenUIComponent, Debug)]
/// Sales overview.
struct RevenueCard {
    /// Card title.
    title: String,
    series: Vec<Series>,
    #[openui(default = 0.0)]
    total: f64,
    status: Option<Status>,
    image: Option<ImageRef>,
    leading: Option<Leading>,
    query: Option<OpenUiBinding<String>>,
    #[openui(actions(ArchiveCard))]
    archive: Option<OpenUiActionPlan>,
    rules: Option<OpenUiRules>,
    data: Option<OpenUiValue>,
    content: Option<OpenUiChildren>,
    #[openui(skip)]
    transient: u32,
}

#[derive(OpenUIComponent)]
/// A dashboard screen.
struct Dashboard {
    title: String,
    cards: Vec<RevenueCard>,
}

#[derive(OpenUIComponent)]
#[openui(name = "KpiCard")]
/// A KPI.
struct Kpi {
    value: f64,
}

#[derive(OpenUIComponent)]
/// An overlay.
struct Overlay {
    #[openui(inline)]
    at: Placement,
}

#[derive(OpenUIComponent)]
/// Metadata.
struct Meta {
    tags: HashMap<String, String>,
    #[openui(default = Vec::<String>::new())]
    labels: Vec<String>,
    #[openui(default = IndexMap::<String, f64>::new())]
    metrics: IndexMap<String, f64>,
}

#[derive(OpenUIComponent)]
/// A minimal card.
struct Mini {
    /// The label.
    label: String,
    tags: Vec<String>,
    #[openui(default = 3)]
    size: i64,
}

#[derive(OpenUIComponent)]
/// Default before required, like the reference Text component.
struct DefaultFirst {
    #[openui(default = String::from("text"))]
    variant: String,
    value: String,
}

#[derive(OpenUIFunction)]
#[openui(returns = String)]
/// Format a price.
struct FormatPrice {
    /// The amount.
    amount: f64,
    currency: String,
}

impl OpenUiFunction for FormatPrice {
    fn call(&self) -> Result<String, String> {
        Ok(format!("{} {:.2}", self.currency, self.amount))
    }
}

#[derive(OpenUIFunction)]
#[openui(returns = f64)]
/// Distance of a point from the origin.
struct Distance {
    point: Placement,
}

impl OpenUiFunction for Distance {
    fn call(&self) -> Result<f64, String> {
        Ok(self.point.x.hypot(self.point.y))
    }
}

#[derive(OpenUIFunction)]
#[openui(returns = Option<f64>)]
/// Distance of a point, when it exists.
struct MaybeDistance {
    point: Placement,
}

impl OpenUiFunction for MaybeDistance {
    fn call(&self) -> Result<Option<f64>, String> {
        Ok(Some(self.point.x.hypot(self.point.y)))
    }
}

#[derive(OpenUITool)]
#[openui(returns = Vec<String>)]
/// Search flights.
struct SearchFlights {
    /// Origin airport.
    from: String,
    to: String,
    #[openui(default = 10)]
    limit: i64,
    date: Option<String>,
}

fn props_from_json(text: &str) -> PropMap {
    let value = Value::from_json(&OrderedJson::parse(text).expect("valid test JSON"));
    match value {
        Value::Object(map) => (*map).clone(),
        _ => panic!("test JSON must be an object"),
    }
}

#[test]
fn choice_specs_and_wire_mapping() {
    let spec = Status::choice_spec();
    assert_eq!(spec.name, "Status");
    assert_eq!(spec.signature, "\"open\" | \"in-progress\" | \"closed\"");
    assert_eq!(
        spec.schema.to_json_string(),
        r#"{"type":"string","enum":["open","in-progress","closed"]}"#
    );
    assert_eq!(
        Status::InProgress.as_wire().to_json_string(),
        "\"in-progress\""
    );
    assert_eq!(
        Status::from_wire(&Value::string("closed")),
        Some(Status::Closed)
    );
    assert_eq!(Status::from_wire(&Value::string("nope")), None);
    assert_eq!(
        <Status as OpenUiPropType>::openui_signature(),
        "\"open\" | \"in-progress\" | \"closed\""
    );

    let priority: ChoiceSpec = Priority::choice_spec();
    assert_eq!(priority.signature, "1 | 3");
    assert_eq!(
        priority.schema.to_json_string(),
        r#"{"type":"number","enum":[1,3]}"#
    );
    assert_eq!(Priority::High.as_wire().to_json_string(), "3");
    assert_eq!(
        Priority::from_wire(&Value::Number(1.0)),
        Some(Priority::Low)
    );
}

#[test]
fn named_model_schema_and_decode() {
    let spec: ModelSpec = Series::model_spec();
    assert_eq!(spec.name, "Series");
    assert!(!spec.inline);
    assert_eq!(spec.signature, "Series");
    assert_eq!(
        spec.schema.to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"name":{"type":"string","description":"Series label."},"#,
            r#""values":{"type":"array","items":{"type":"number"}}},"#,
            r#""required":["name","values"],"additionalProperties":false,"id":"Series","#,
            r#""description":"One data series."}"#
        )
    );

    let props = props_from_json(r#"{"name":"North","values":[1,2.5],"extra":true}"#);
    let series = Series::model_from_props(&props).expect("decodes");
    assert_eq!(series.name, "North");
    assert_eq!(series.values, vec![1.0, 2.5]);
    assert_eq!(
        Series::model_from_props(&props_from_json(r#"{"name":"North"}"#)),
        Err(DecodeError::missing("values"))
    );
    assert_eq!(
        Series::model_from_props(&props_from_json(r#"{"name":1,"values":[]}"#))
            .expect_err("mistyped")
            .path,
        "name"
    );

    let mut defs = Defs::new();
    <Series as OpenUiModelSchema>::openui_model_defs(&mut defs);
    assert!(defs.get("Series").is_some());
}

#[test]
fn inline_models_and_unions() {
    let image = ImageRef::model_spec();
    assert!(image.inline);
    assert_eq!(
        image.schema.to_json_string(),
        r#"{"type":"object","properties":{"src":{"type":"string"},"alt":{"type":"string"}},"required":["src"],"additionalProperties":false}"#
    );
    assert_eq!(image.signature, "{src: string, alt?: string}");

    let leading = Leading::model_spec();
    assert!(leading.inline);
    assert_eq!(leading.signature, "string | {src: string, alt?: string}");
    assert_eq!(
        leading.schema.to_json_string(),
        concat!(
            r#"{"anyOf":[{"type":"string"},{"type":"object","properties":{"src":{"type":"string"},"#,
            r#""alt":{"type":"string"}},"required":["src"],"additionalProperties":false}]}"#
        )
    );

    let text = Leading::openui_model_decode(&Value::string("hello")).expect("text case");
    assert_eq!(text, Leading::Text("hello".to_owned()));
    let image_value =
        Value::from_json(&OrderedJson::parse(r#"{"src":"a.png"}"#).expect("valid test JSON"));
    assert_eq!(
        Leading::openui_model_decode(&image_value),
        Ok(Leading::Image(ImageRef {
            src: "a.png".to_owned(),
            alt: None,
        }))
    );
}

#[test]
fn self_referential_model_uses_ref_without_recursion() {
    let spec = TreeNode::model_spec();
    assert_eq!(
        spec.schema.to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"label":{"type":"string"},"children":{"type":"array","#,
            r##""items":{"$ref":"#/$defs/TreeNode"}}},"required":["label","children"],"##,
            r#""additionalProperties":false,"id":"TreeNode","description":"A tree node."}"#
        )
    );
    let mut defs = Defs::new();
    <TreeNode as OpenUiModelSchema>::openui_model_defs(&mut defs);
    assert!(defs.get("TreeNode").is_some());
}

#[test]
fn named_union_is_referenced_and_recursive_safe() {
    let spec = Node::model_spec();
    assert_eq!(spec.name, "Node");
    assert!(!spec.inline);
    assert_eq!(spec.signature, "Node");
    assert_eq!(
        spec.schema.to_json_string(),
        concat!(
            r##"{"anyOf":[{"type":"string"},{"type":"array","items":{"$ref":"#/$defs/Node"}}],"##,
            r#""id":"Node"}"#
        )
    );
    let mut defs = Defs::new();
    <Node as OpenUiModelSchema>::openui_model_defs(&mut defs);
    assert!(defs.get("Node").is_some());
    assert_eq!(
        Node::openui_model_decode(&Value::string("leaf")),
        Ok(Node::Leaf("leaf".to_owned()))
    );
}

#[test]
fn choice_default_is_written_as_its_wire_value() {
    let spec = StatusFilter::component_spec();
    assert_eq!(
        spec.signature,
        "StatusFilter(status?: \"open\" | \"in-progress\" | \"closed\")"
    );
    assert_eq!(
        spec.props[0].schema.to_json_string(),
        r#"{"type":"string","enum":["open","in-progress","closed"]}"#
    );
    assert_eq!(
        spec.props[0].default,
        Some(OrderedJson::String("open".to_owned()))
    );
    let decoded = StatusFilter::from_props(&props_from_json("{}")).expect("default decodes");
    assert_eq!(decoded.status, Status::Open);
}

#[test]
fn component_spec_is_ordered_and_typed() {
    let spec: ComponentSpec = RevenueCard::component_spec();
    assert_eq!(spec.name, "RevenueCard");
    assert_eq!(spec.description.as_deref(), Some("Sales overview."));
    let names: Vec<&str> = spec.props.iter().map(|prop| prop.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "title", "series", "total", "status", "image", "leading", "query", "archive", "rules",
            "data", "content"
        ]
    );
    assert_eq!(spec.props[0].description.as_deref(), Some("Card title."));
    assert_eq!(
        spec.props[1].schema.to_json_string(),
        r##"{"type":"array","items":{"$ref":"#/$defs/Series"}}"##
    );
    assert_eq!(spec.props[2].default, Some(OrderedJson::Number(0.0)));
    assert!(spec.props[2].is_optional());
    assert!(spec.props[6].bindable);
    assert_eq!(
        spec.props[7].schema.to_json_string(),
        r##"{"$ref":"#/$defs/ArchiveCard"}"##
    );
    assert_eq!(spec.props[7].signature, "@ArchiveCard");
    assert_eq!(
        spec.signature,
        concat!(
            r#"RevenueCard(title: string, series: Series[], total?: number, "#,
            r#"status?: "open" | "in-progress" | "closed", "#,
            r#"image?: {src: string, alt?: string}, "#,
            r#"leading?: string | {src: string, alt?: string}, "#,
            r#"query?: $binding<string>, archive?: @ArchiveCard, "#,
            r#"rules?: {required?: boolean, email?: boolean, url?: boolean, numeric?: boolean, "#,
            r#"min?: number, max?: number, minLength?: number, maxLength?: number, pattern?: string}, "#,
            r#"data?: any, content?: any[])"#
        )
    );

    let schema = spec.schema();
    assert_eq!(
        schema.get("id").and_then(OrderedJson::as_str),
        Some("RevenueCard")
    );
    assert_eq!(
        schema.get("description").and_then(OrderedJson::as_str),
        Some("Sales overview.")
    );
    assert_eq!(
        schema
            .get("required")
            .and_then(OrderedJson::as_array)
            .map(|required| required.len()),
        Some(3)
    );
}

#[test]
fn minimal_schema_snapshot() {
    assert_eq!(
        Mini::component_spec().schema().to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"#,
            r#""label":{"type":"string","description":"The label."},"#,
            r#""tags":{"type":"array","items":{"type":"string"}},"#,
            r#""size":{"default":3,"type":"number"}},"#,
            r#""required":["label","tags","size"],"additionalProperties":false,"id":"Mini","description":"A minimal card."}"#
        )
    );
    assert_eq!(
        Mini::component_spec().signature,
        "Mini(label: string, tags: string[], size?: number)"
    );
}

#[test]
fn field_inline_and_maps() {
    let dashboard = Dashboard::component_spec();
    assert_eq!(
        dashboard.props[1].schema.to_json_string(),
        r##"{"type":"array","items":{"$ref":"#/$defs/RevenueCard"}}"##
    );
    assert_eq!(Kpi::component_spec().name, "KpiCard");

    let overlay = Overlay::component_spec();
    assert_eq!(
        overlay.props[0].schema.to_json_string(),
        r#"{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"}},"required":["x","y"],"additionalProperties":false}"#
    );
    assert_eq!(overlay.signature, "Overlay(at: {x: number, y: number})");

    let meta = Meta::component_spec();
    assert_eq!(
        meta.props[0].schema.to_json_string(),
        r#"{"type":"object","propertyNames":{"type":"string"},"additionalProperties":{"type":"string"}}"#
    );
    assert_eq!(meta.props[1].default, Some(OrderedJson::Array(Vec::new())));
    assert_eq!(
        meta.props[2].default,
        Some(OrderedJson::Object(Default::default()))
    );
    assert_eq!(
        meta.signature,
        "Meta(tags: Record<string, string>, labels?: string[], metrics?: Record<string, number>)"
    );
    let decoded = Meta::from_props(&props_from_json(r#"{"tags":{"a":"b"}}"#)).expect("decodes");
    assert_eq!(decoded.tags.get("a").map(String::as_str), Some("b"));
    assert!(decoded.labels.is_empty());
    assert!(decoded.metrics.is_empty());
}

#[test]
fn component_decoding_defaults_and_errors() {
    let card = RevenueCard::from_props(&props_from_json(
        r#"{
            "title": "Q4",
            "series": [{"name": "North", "values": [1, 2.5]}],
            "total": 12,
            "status": "in-progress",
            "image": {"src": "a.png"},
            "leading": "hello",
            "query": "typed",
            "rules": {"required": true, "minLength": 3},
            "data": {"x": 1},
            "content": [{"type": "Card"}]
        }"#,
    ))
    .expect("decodes");

    assert_eq!(card.title, "Q4");
    assert_eq!(card.series[0].name, "North");
    assert_eq!(card.total, 12.0);
    assert_eq!(card.status, Some(Status::InProgress));
    assert_eq!(
        card.image.as_ref().map(|image| image.src.as_str()),
        Some("a.png")
    );
    assert_eq!(card.leading, Some(Leading::Text("hello".to_owned())));
    assert_eq!(
        card.query,
        Some(OpenUiBinding {
            target: String::new(),
            value: Some("typed".to_owned()),
        })
    );
    assert_eq!(card.transient, 0);
    let rules = card.rules.expect("rules decoded");
    assert_eq!(rules.required, Some(true));
    assert_eq!(rules.min_length, Some(3.0));
    assert_eq!(card.data.expect("data").0.type_name(), "object");
    assert_eq!(card.content.expect("children").len(), 1);

    let missing =
        RevenueCard::from_props(&props_from_json(r#"{"series":[]}"#)).expect_err("title missing");
    assert_eq!(missing, DecodeError::missing("title"));

    let mut mistyped = props_from_json(r#"{"title":"Q4","series":[]}"#);
    mistyped.insert("total".to_owned(), Value::string("nope"));
    let error = RevenueCard::from_props(&mistyped).expect_err("total mistyped");
    assert_eq!(error.path, "total");

    let defaulted = RevenueCard::from_props(&props_from_json(r#"{"title":"Q4","series":[]}"#))
        .expect("default total");
    assert_eq!(defaulted.total, 0.0);
}

#[test]
fn action_function_and_tool_specs() {
    let action = ArchiveCard::action_spec();
    assert_eq!(action.signature, "ArchiveCard(id: string)");
    assert_eq!(
        ArchiveCard::openui_action_def().to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"id":{"type":"string","description":"Card id."}},"#,
            r#""required":["id"],"additionalProperties":false,"id":"ArchiveCard","#,
            r#""description":"Archive a card."}"#
        )
    );
    assert_eq!(
        <ArchiveCard as OpenUiPropType>::openui_signature(),
        "@ArchiveCard"
    );
    let plan = ActionPlan {
        steps: vec![ActionStep::CustomAction {
            name: "ArchiveCard".into(),
            params: [("id".to_owned(), Value::string("card-1"))]
                .into_iter()
                .collect(),
        }],
    };
    assert_eq!(
        <ArchiveCard as OpenUiPropType>::openui_decode(&Value::Plan(Arc::new(plan))),
        Ok(ArchiveCard {
            id: "card-1".to_owned()
        })
    );
    let action_args = props_from_json(r#"{"id":"card-1"}"#);
    assert_eq!(
        ArchiveCard::action_from_args(&action_args),
        Ok(ArchiveCard {
            id: "card-1".to_owned()
        })
    );

    let function = FormatPrice::function_spec();
    assert_eq!(
        function.signature,
        "FormatPrice(amount: number, currency: string) → string"
    );
    let args = props_from_json(r#"{"amount":2.5,"currency":"USD"}"#);
    let parser = FormatPrice::function_from_args(&args).expect("args");
    assert_eq!(parser.call(), Ok("USD 2.50".to_owned()));

    let distance = Distance::function_spec();
    assert_eq!(distance.signature, "Distance(point: Placement) → number");
    assert_eq!(
        distance
            .schema()
            .get("params")
            .and_then(|params| params.get("properties"))
            .and_then(|properties| properties.get("point"))
            .map(OrderedJson::to_json_string),
        Some(
            r#"{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"}},"required":["x","y"],"additionalProperties":false}"#
                .to_owned()
        )
    );

    let tool = SearchFlights::tool_spec();
    assert_eq!(tool.name, "search_flights");
    assert_eq!(
        tool.input_schema.to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"from":{"type":"string","description":"Origin airport."},"#,
            r#""to":{"type":"string"},"limit":{"default":10,"type":"number"},"#,
            r#""date":{"type":"string"}},"required":["from","to"]}"#
        )
    );
    assert_eq!(
        tool.output_schema.to_json_string(),
        r#"{"type":"array","items":{"type":"string"}}"#
    );
}

#[test]
fn default_before_required_is_valid_and_defaulted_props_are_optional_in_schemas() {
    let spec = DefaultFirst::component_spec();
    assert_eq!(
        spec.signature,
        "DefaultFirst(variant?: string, value: string)"
    );
    assert_eq!(
        spec.schema().to_json_string(),
        concat!(
            r#"{"type":"object","properties":{"#,
            r#""variant":{"default":"text","type":"string"},"#,
            r#""value":{"type":"string"}},"#,
            r#""required":["variant","value"],"additionalProperties":false,"id":"DefaultFirst","#,
            r#""description":"Default before required, like the reference Text component."}"#
        )
    );
}

#[test]
fn optional_function_return_is_nullable_in_the_schema_only() {
    let spec = MaybeDistance::function_spec();
    assert_eq!(
        spec.signature, "MaybeDistance(point: Placement) → number",
        "the prompt signature keeps the inner type"
    );
    assert_eq!(
        spec.returns
            .as_ref()
            .map(OrderedJson::to_json_string)
            .as_deref(),
        Some(r#"{"anyOf":[{"type":"number"},{"type":"null"}]}"#)
    );
    assert_eq!(
        spec.schema()
            .get("returns")
            .map(OrderedJson::to_json_string)
            .as_deref(),
        Some(r#"{"anyOf":[{"type":"number"},{"type":"null"}]}"#)
    );
}

#[test]
fn duplicate_typed_component_registration_is_rejected() {
    let error = TypedLibrary::new()
        .root::<Mini>()
        .component::<Mini>()
        .build()
        .expect_err("a component may only be registered once");
    assert!(matches!(
        error,
        openui_gpui::core::error::OpenUiLibraryError::DuplicateComponent { ref name }
            if name == "Mini"
    ));
}

#[test]
fn library_assembles_and_validates() {
    let library: Library = TypedLibrary::new()
        .id("test")
        .root::<Dashboard>()
        .component::<RevenueCard>()
        .component::<Overlay>()
        .component::<Meta>()
        .model::<Series>()
        .function::<FormatPrice>()
        .action::<ArchiveCard>()
        .tool::<SearchFlights>()
        .group(
            "Charts",
            ["Dashboard", "RevenueCard"],
            ["- Use RevenueCard."],
        )
        .build()
        .expect("valid library");
    library.spec().validate().expect("validated spec");

    assert_eq!(library.root(), Some("Dashboard"));
    assert_eq!(
        library
            .component("RevenueCard")
            .expect("RevenueCard")
            .signature,
        RevenueCard::component_spec().signature
    );
    assert!(library.component("Series").is_some());
    assert_eq!(
        library.function("FormatPrice").expect("function").signature,
        "FormatPrice(amount: number, currency: string) → string"
    );
    assert!(library.action("ArchiveCard").is_some());
    assert_eq!(library.tools().len(), 1);

    let prompt = library.prompt(&PromptOptions::default());
    assert!(prompt.contains("RevenueCard"));
    assert!(prompt.contains("FormatPrice"));

    let spec_json = library.to_spec_json();
    assert!(spec_json.contains("\"$defs\""));
    assert!(spec_json.contains("\"Series\""));
    assert!(!spec_json.contains("\"tools\":[]"));
}
