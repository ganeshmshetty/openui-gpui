//! Scripted demo conversations.
//!
//! Every scenario is written in OpenUI Lang against the standard library. A
//! scenario streams its first assistant turn, then answers the buttons and
//! forms inside that turn with one or two scripted follow-ups. All of it runs
//! with zero API key.

use openui_gpui::Value;

/// A built-in example.
pub struct Scenario {
    /// Stable id.
    #[allow(dead_code)]
    pub id: &'static str,
    /// Sidebar / empty-state title.
    pub title: &'static str,
    /// Empty-state subtitle.
    pub subtitle: &'static str,
    /// The user prompt posted when the card is clicked.
    pub prompt: &'static str,
    /// Initial assistant program.
    pub source: &'static str,
    /// A small edit-mode patch for this program.
    pub edit_patch: &'static str,
    /// Scripted follow-up turns.
    pub followups: &'static [FollowUp],
}

/// A scripted follow-up turn.
pub struct FollowUp {
    /// A case-insensitive substring matched against the action message.
    pub trigger: &'static str,
    /// The user message shown in the timeline.
    pub user_text: &'static str,
    /// The assistant program.
    pub source: &'static str,
}

/// Every built-in example, in display order.
pub const SCENARIOS: &[Scenario] = &[
    TOKYO,
    REVENUE,
    OFFSITE,
    COMPARE,
    CARDS_AND_MEDIA,
    WORKSPACE_DATA,
];

const TOKYO: Scenario = Scenario {
    id: "tokyo",
    title: "Weekend in Tokyo",
    subtitle: "A tabbed itinerary, a quiet budget, and two decisions.",
    prompt: "Plan a calm weekend in Tokyo for me",
    source: r#"$budget = "balanced"
root = Card([header, intro, tabs, budgetHeader, budgetMetrics, budgetNote, actions])
header = CardHeader("Weekend in Tokyo", "Two unhurried days in March · neighborhoods, food, and room to wander")
intro = TextContent("I kept the days light on purpose: one west-side morning, one east-side afternoon, and dinner left open for whichever street looks good. Prices are per person and exclude flights.")
tabs = Tabs([satTab, sunTab])
satTab = TabItem("sat", "Saturday", [satList])
sunTab = TabItem("sun", "Sunday", [sunList])
satList = ListBlock([sat1, sat2, sat3])
sunList = ListBlock([sun1, sun2])
sat1 = ListItem("8:30 · Meiji Jingu", "A forest walk before the crowds arrive")
sat2 = ListItem("11:00 · Shibuya", "Record shops, then lunch at a standing soba counter")
sat3 = ListItem("18:30 · Ebisu", "Yakitori alley, then an early night")
sun1 = ListItem("9:00 · Yanaka", "Temple lanes, coffee, and old Tokyo")
sun2 = ListItem("15:00 · Ueno", "One museum hour, then the Skyliner to Narita")
budgetHeader = CardHeader("Budget", "Two days, per person")
budgetMetrics = Stack([airFare, hotel, food], "row", "m")
airFare = MetricIndicatorInline("¥4,200", "Rail + local transit")
hotel = MetricIndicatorInline("¥18,000", "One night, 3-star")
food = MetricIndicatorInline("¥9,500", "Food & coffee")
budgetNote = TextContent("Current budget style: " + $budget)
actions = Buttons([leanBtn, bookBtn])
leanBtn = Button("Make it leaner", Action([@Set($budget, "lean"), @ToAssistant("Make the Tokyo weekend leaner")]), "secondary")
bookBtn = Button("Book the Shinkansen", @ToAssistant("Book the Shinkansen for Saturday morning"), "primary")"#,
    edit_patch: r#"hotel = MetricIndicatorInline("¥24,000", "One night, ryokan")
budgetNote = TextContent("Current budget style: " + $budget + " · ryokan stay")"#,
    followups: &[
        FollowUp {
            trigger: "make the tokyo weekend leaner",
            user_text: "Make the Tokyo weekend leaner",
            source: r#"root = Card([header, leanHeader, budgetMetrics, leanNote, backBtn])
header = CardHeader("Weekend in Tokyo", "Leaner version · still two unhurried days")
leanHeader = Callout("success", "Saved about ¥7,800", "Swapped the hotel to a capsule stay and moved two meals to standing counters.")
budgetMetrics = Stack([rail, capsule, food], "row", "m")
rail = MetricIndicatorInline("¥4,200", "Rail + local transit")
capsule = MetricIndicatorInline("¥6,800", "Capsule stay")
food = MetricIndicatorInline("¥5,100", "Standing counters")
leanNote = TextContent("The shape of the trip stays the same: Meiji Jingu, Shibuya, Ebisu, and Yanaka are all within twenty minutes of the new stay.")
backBtn = Button("Show the balanced plan again", @ToAssistant("Show the balanced Tokyo plan"), "secondary")"#,
        },
        FollowUp {
            trigger: "show the balanced tokyo plan",
            user_text: "Show the balanced Tokyo plan",
            source: r#"root = Card([header, intro, choices])
header = CardHeader("Weekend in Tokyo", "Back to the balanced version")
intro = TextContent("The balanced plan keeps the 3-star hotel near Ebisu and one proper sit-down dinner. Switch between the two days above whenever you like.")
choices = FollowUpBlock([c1, c2])
c1 = FollowUpItem("Make the Tokyo weekend leaner")
c2 = FollowUpItem("Book the Shinkansen for Saturday morning")"#,
        },
        FollowUp {
            trigger: "book the shinkansen",
            user_text: "Book the Shinkansen for Saturday morning",
            source: r#"root = Card([header, confirmation, details, note])
header = CardHeader("Shinkansen hold", "Saturday · Tokyo Station → Kyoto")
confirmation = Callout("success", "Seat held for 15 minutes", "Two reserved seats on the 7:12 departure. No payment has been taken.")
details = ListBlock([d1, d2, d3])
d1 = ListItem("Outbound", "Tokyo 07:12 → Kyoto 09:27")
d2 = ListItem("Return", "Kyoto 18:40 → Tokyo 21:05")
d3 = ListItem("Fare", "¥28,400 for two seats")
note = TextContent("Tell me if you would rather leave later; the hold can move to any morning departure.")"#,
        },
    ],
};

const REVENUE: Scenario = Scenario {
    id: "revenue",
    title: "Q4 Revenue Dashboard",
    subtitle: "KPI cards and native charts that respond to a timeframe.",
    prompt: "Show me our Q4 revenue dashboard",
    source: r#"$range = "Q4"
root = Card([header, intro, kpis, charts, insights, rangeNote, rangeButtons])
header = CardHeader("Q4 Revenue Dashboard", "October–December · all figures USD")
intro = TextContent("Revenue closed at $4.82M for the quarter, up 18.4% year over year. Product carried the quarter; services grew faster from a smaller base.")
kpis = SnippetCardBlock([revCard, growthCard, marginCard], "grid", true)
revCard = SnippetCardItem("rev", revLhs, revRhs)
revLhs = IconText(Icon("circle-dollar-sign", "finance"), "neutral", "m", "Quarterly Revenue", "Oct–Dec total", false, "horizontal")
revRhs = BoldText("number", "$4.82M", "+18.4%", "metric")
growthCard = SnippetCardItem("growth", growthLhs, growthRhs)
growthLhs = IconText(Icon("trending-up", "charts"), "success", "m", "YoY Growth", "vs prior year", false, "horizontal")
growthRhs = BoldText("number", "18.4%", "+3.1 pts", "metric")
marginCard = SnippetCardItem("margin", marginLhs, marginRhs)
marginLhs = IconText(Icon("percent", "finance"), "info", "m", "Gross Margin", "Blended rate", false, "horizontal")
marginRhs = BoldText("number", "72.6%", "+1.8%", "metric")
charts = Tabs([barTab, lineTab, areaTab, hbarTab, pieTab, radarTab, radialTab, stackedTab, scatterTab])
barTab = TabItem("bars", "Bar", [barChart])
lineTab = TabItem("line", "Trend", [lineChart])
areaTab = TabItem("area", "Area", [areaChart])
hbarTab = TabItem("hbar", "Channels", [hbarChart])
pieTab = TabItem("pie", "Mix", [pieChart])
radarTab = TabItem("radar", "Radar", [radarChart])
radialTab = TabItem("radial", "Goals", [radialChart])
stackedTab = TabItem("stacked", "Share", [stackedChart])
scatterTab = TabItem("scatter", "Deals", [scatterChart])
barChart = BarChart(["Oct", "Nov", "Dec"], [productSeries, servicesSeries], "grouped", "Month", "Revenue ($k)")
productSeries = Series("Product", [1180, 1290, 1420])
servicesSeries = Series("Services", [180, 210, 240])
lineChart = LineChart(months, [planSeries, actualSeries], "natural", "Month", "Revenue ($k)")
months = ["Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
planSeries = Series("Plan", [980, 1010, 1040, 1100, 1150, 1200])
actualSeries = Series("Actual", [1000, 1060, 1090, 1360, 1500, 1660])
areaChart = AreaChart(months, [actualSeries, planSeries], "natural", "Month", "Revenue ($k)")
hbarChart = HorizontalBarChart(["Direct", "Partner", "Self-Serve", "Marketplace"], [Series("Q4 ($k)", [2140, 1180, 980, 520])], "grouped", "Revenue ($k)", "Channel")
pieChart = PieChart(["Product", "Services", "Partners"], [61, 27, 12], "donut")
radarChart = RadarChart(["Retention", "Expansion", "Velocity", "Margin", "NPS"], [Series("Q4", [92, 84, 78, 88, 81]), Series("Target", [85, 80, 75, 82, 78])])
radialChart = RadialChart(["Enterprise", "Mid-Market", "Self-Serve"], [92, 78, 64])
stackedChart = SingleStackedBarChart(["Product", "Services", "Partners"], [2940, 1300, 580])
scatterChart = ScatterChart([ScatterSeries("Enterprise", [Point(12, 140, 24), Point(28, 290, 36), Point(45, 420, 48)]), ScatterSeries("Mid-Market", [Point(8, 65, 16), Point(19, 135, 22), Point(34, 210, 28)])], "Sales Cycle (days)", "ACV ($k)")
insights = TextCallout("info", "Chart Insights Summary", "The **Donut Chart** shows **Product (61%)** driving core revenue, while the **Horizontal Bar** and **Radar** tabs compare channel mix against Q4 targets.")
rangeNote = TextContent("Viewing " + $range + " · updated two minutes ago")
rangeButtons = Buttons([q4Btn, q3Btn, channelBtn])
q4Btn = Button("Q4", Action([@Set($range, "Q4"), @ToAssistant("Show Q4 revenue")]), "primary")
q3Btn = Button("Q3", Action([@Set($range, "Q3"), @ToAssistant("Show Q3 revenue")]), "secondary")
channelBtn = Button("Break down by channel", @ToAssistant("Break down revenue by channel"), "secondary")"#,
    edit_patch: r#"revCard = SnippetCardItem("rev", revLhs, revRhsEdit)
revRhsEdit = BoldText("number", "$4.94M", "+19.1%", "metric")
growthCard = SnippetCardItem("growth", growthLhs, growthRhsEdit)
growthRhsEdit = BoldText("number", "19.1%", "+3.9 pts", "metric")"#,
    followups: &[
        FollowUp {
            trigger: "show q3 revenue",
            user_text: "Show Q3 revenue",
            source: r#"root = Card([header, intro, kpis, charts, backBtn])
header = CardHeader("Q3 Revenue Dashboard", "July–September · all figures USD")
intro = TextContent("Q3 closed at $3.44M, up 12.1% year over year. August was the soft month; September recovered on two enterprise renewals.")
kpis = Stack([rev, growth, margin], "row", "m")
rev = MetricIndicatorInline("$3.44M", "Quarterly revenue", { direction: "up", value: 12.1 })
growth = MetricIndicatorInline("12.1%", "YoY growth", { direction: "up", value: 1.4 })
margin = MetricIndicatorInline("70.8%", "Gross margin", { direction: "up", value: 0.7 })
charts = Tabs([barTab, lineTab])
barTab = TabItem("bars", "By month", [barChart])
lineTab = TabItem("line", "Trend", [lineChart])
barChart = BarChart(["Jul", "Aug", "Sep"], [productSeries, servicesSeries], "grouped", "Month", "Revenue ($k)")
productSeries = Series("Product", [820, 790, 940])
servicesSeries = Series("Services", [150, 160, 180])
lineChart = LineChart(["May", "Jun", "Jul", "Aug", "Sep"], [actualSeries], "linear", "Month", "Revenue ($k)")
actualSeries = Series("Actual", [860, 910, 970, 950, 1120])
backBtn = Button("Back to Q4", Action([@Set($range, "Q4"), @ToAssistant("Show Q4 revenue")]), "secondary")"#,
        },
        FollowUp {
            trigger: "show q4 revenue",
            user_text: "Show Q4 revenue",
            source: r#"root = Card([header, summary, channels])
header = CardHeader("Q4 Revenue Dashboard", "The quarter at a glance")
summary = TextContent("Q4 landed at $4.82M. Product was 88% of revenue; services grew 24% quarter over quarter from a smaller base. Net revenue retention finished at 118%.")
channels = Table([channelCol, revenueCol, growthCol])
channelCol = Col("Channel", ["Direct", "Partner", "Self-serve", "Marketplace"])
revenueCol = Col("Revenue ($k)", [2140, 1180, 980, 520])
growthCol = Col("QoQ", ["+19%", "+22%", "+11%", "+6%"])"#,
        },
        FollowUp {
            trigger: "break down revenue by channel",
            user_text: "Break down revenue by channel",
            source: r#"root = Card([header, intro, table, callout])
header = CardHeader("Revenue by channel", "Q4 · $4.82M total")
intro = TextContent("Direct is still the quiet engine: it grew 19% without extra spend. Partner revenue is smaller but compounding faster.")
table = Table([channelCol, revenueCol, shareCol, growthCol])
channelCol = Col("Channel", ["Direct", "Partner", "Self-serve", "Marketplace"])
revenueCol = Col("Revenue ($k)", [2140, 1180, 980, 520])
shareCol = Col("Share", ["44.4%", "24.5%", "20.3%", "10.8%"])
growthCol = Col("QoQ", ["+19%", "+22%", "+11%", "+6%"])
callout = Callout("info", "Worth a closer look", "Partner revenue has grown for four quarters in a row, but it is concentrated in two resellers.")"#,
        },
    ],
};

const OFFSITE: Scenario = Scenario {
    id: "offsite",
    title: "Team Offsite Form",
    subtitle: "A validated form that submits real state.",
    prompt: "Help me plan a team offsite",
    source: r#"$size = [12]
root = Card([header, intro, form])
header = CardHeader("Team offsite", "Two days, somewhere we can all breathe")
intro = TextContent("Tell me the shape of the group. I will turn it into a short venue list, a rough budget, and a two-day agenda with real breaks in it.")
form = Form("offsite", formButtons, [teamField, monthField, sizeField, lengthField, dietField, notesField])
teamField = FormControl("Team name", teamInput)
monthField = FormControl("Preferred month", monthSelect, "We will check venue availability for this month")
sizeField = FormControl("Headcount", sizeSlider)
lengthField = FormControl("Run time", lengthSelect)
dietField = FormControl("Dietary needs", dietGroup, "Select everything that applies")
notesField = FormControl("Anything else?", notesInput, "Optional")
teamInput = Input("team", "e.g. Platform", "text", { required: true, minLength: 2 })
monthSelect = Select("month", monthItems, "Choose a month", { required: true })
monthItems = [SelectItem("may", "May"), SelectItem("jun", "June"), SelectItem("sep", "September")]
sizeSlider = Slider("size", "continuous", 4, 24, 1, $size, "People")
lengthSelect = Select("days", lengthItems, "Choose a length", { required: true })
lengthItems = [SelectItem("one", "One day"), SelectItem("two", "Two days")]
dietGroup = CheckBoxGroup("diet", [vegItem, gfItem])
vegItem = CheckBoxItem("Vegetarian", "At least one vegetarian main", "veg")
gfItem = CheckBoxItem("Gluten-free", "Label everything clearly", "gf")
notesInput = TextArea("notes", "Accessibility, timing, anything we should not miss", 3)
formButtons = Buttons([sendBtn, venueBtn])
sendBtn = Button("Plan the offsite", @ToAssistant("Plan the team offsite"), "primary")
venueBtn = Button("Suggest a venue only", @ToAssistant("Suggest a venue only"), "secondary")"#,
    edit_patch: r#"intro = TextContent("Tell me the shape of the group. I will turn it into a short venue list, a generous budget, and a two-day agenda with real breaks in it.")"#,
    followups: &[
        FollowUp {
            trigger: "plan the team offsite",
            user_text: "Plan the team offsite",
            source: r#"root = Card([header, intro, details, budget, agenda, note])
header = CardHeader("Offsite brief", "A first shape to react to")
intro = TextContent("I would keep this close to home: one venue, one night, and a loose agenda with long lunches. The goal is conversation, not logistics.")
details = ListBlock([d1, d2, d3])
d1 = ListItem("Venue", "A converted warehouse outside the city, one meeting room and a garden")
d2 = ListItem("Format", "One working day, one walking day, dinner together on the first night")
d3 = ListItem("Group size", "The whole team, split into pairs for the walking day")
budget = Stack([venueMetric, foodMetric, stayMetric], "row", "m")
venueMetric = MetricIndicatorInline("$2,400", "Venue + meeting room")
foodMetric = MetricIndicatorInline("$1,900", "Food, two days")
stayMetric = MetricIndicatorInline("$3,200", "One night")
agenda = ListBlock([a1, a2, a3])
a1 = ListItem("Day one, morning", "Arrive, coffee, one honest retro")
a2 = ListItem("Day one, afternoon", "Two workshops, then a long break outdoors")
a3 = ListItem("Day two", "Walking conversations, lunch, and an early finish")
note = TextContent("Tell me what to change — budget, distance, or the balance between working and walking — and I will tighten the plan.")"#,
        },
        FollowUp {
            trigger: "suggest a venue only",
            user_text: "Suggest a venue only",
            source: r#"root = Card([header, intro, venues, callout])
header = CardHeader("Three venues to look at", "Sorted by how easy the day would feel")
intro = TextContent("These all fit a group of twelve with one night and one working room. I picked for calm rather than for a long activity list.")
venues = ListBlock([v1, v2, v3])
v1 = ListItem("The Old Print Works", "Twelve minutes from the station, garden, one large room")
v2 = ListItem("Field House", "Forty minutes out, countryside, excellent food")
v3 = ListItem("Harbour Studios", "Waterfront, walkable, two smaller rooms")
callout = Callout("warning", "Book soon", "May and June weekends are already thin at Field House.")"#,
        },
    ],
};

const COMPARE: Scenario = Scenario {
    id: "compare",
    title: "Compare Rust GUI Frameworks",
    subtitle: "A sortable table, a code sample, and follow-up chips.",
    prompt: "Compare Rust GUI frameworks for a native chat app",
    source: r#"root = Card([header, intro, callout, table, codeHeader, code, follow])
header = CardHeader("Rust GUI frameworks", "A practical comparison for a desktop app in 2026")
intro = TextContent("The honest answer depends on what you already know and how much widget coverage you need. For a chat surface with rich streaming content, GPUI is unusually pleasant; it gives you layout, text shaping, and a GPU canvas without a web view.")
callout = Callout("info", "Pick by constraint", "Need a native accessibility tree and GPU rendering? Start with GPUI. Need every widget on day one? egui is still the pragmatic choice. Need a design-first cross-platform binary? Look at Slint.")
table = Table([nameCol, renderCol, widgetsCol, fitCol])
nameCol = Col("Framework", ["GPUI", "egui", "Iced", "Slint"])
renderCol = Col("Rendering", ["GPU · Metal/Vulkan", "GPU · wgpu", "GPU · wgpu", "GPU + software"])
widgetsCol = Col("Widgets", ["Bring your own", "Batteries included", "Growing", "Design-first"])
fitCol = Col("Best fit", ["Zed-style apps", "Tools & prototypes", "Cross-platform apps", "Embedded & polished"])
codeHeader = CardHeader("Minimal GPUI window", "The smallest useful hello world")
code = CodeBlock("rust", "use gpui::*;\n\nstruct Hello;\n\nimpl Render for Hello {\n    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {\n        div().size_full().child(\"Hello from GPUI\")\n    }\n}\n\nfn main() {\n    Application::new().run(|cx| {\n        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Hello)).ok();\n    });\n}")
follow = FollowUpBlock([f1, f2])
f1 = FollowUpItem("Show a GPUI component example")
f2 = FollowUpItem("Compare bundle size and startup time")"#,
    edit_patch: r#"callout = Callout("success", "Our pick", "For this showcase we chose GPUI: native text, a real accessibility tree, and a canvas that is fast enough for streaming charts.")"#,
    followups: &[
        FollowUp {
            trigger: "show a gpui component example",
            user_text: "Show a GPUI component example",
            source: r#"root = Card([header, intro, code, note])
header = CardHeader("A GPUI component", "Stateful, plain Rust, no web view")
intro = TextContent("A component is just a type that renders an element tree. State lives in an `Entity`, and the framework re-renders when you notify it.")
code = CodeBlock("rust", "struct Counter {\n    count: i32,\n}\n\nimpl Render for Counter {\n    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {\n        div()\n            .flex()\n            .gap_2()\n            .child(format!(\"Count: {}\", self.count))\n            .child(Button::new(\"increment\").on_click(cx.listener(|this, _, cx| {\n                this.count += 1;\n                cx.notify();\n            })))\n    }\n}")
note = Callout("success", "The important part", "Layout, text shaping, input, and animation are all in the framework. You bring the domain widgets.")"#,
        },
        FollowUp {
            trigger: "compare bundle size and startup time",
            user_text: "Compare bundle size and startup time",
            source: r#"root = Card([header, intro, table, note])
header = CardHeader("Bundle & startup", "Rough numbers for a stripped release build")
intro = TextContent("These are order-of-magnitude figures from small apps, not benchmarks. A GPUI binary is mostly the GPU and text stacks; there is no runtime to boot.")
table = Table([nameCol, sizeCol, startCol])
nameCol = Col("Framework", ["GPUI", "egui", "Iced", "Slint"])
sizeCol = Col("Binary", ["22–35 MB", "9–15 MB", "14–22 MB", "8–18 MB"])
startCol = Col("Cold start", ["~120 ms", "~80 ms", "~150 ms", "~60 ms"])
note = Callout("info", "Measure on your target", "Startup is dominated by font discovery and GPU surface creation. Measure with your real fonts and window size.")"#,
        },
    ],
};

const CARDS_AND_MEDIA: Scenario = Scenario {
    id: "cards-media",
    title: "Cards, Carousel & Media",
    subtitle: "Snippet, Overview, Context, Composite, Visual cards, and Carousel.",
    prompt: "Show variations of cards, carousel, and icons",
    source: r#"root = Card([header, overviewHeader, overviewGrid, contextHeader, contextGrid, compositeHeader, compositeGrid, carouselHeader, slideCarousel, visualHeader, visualGrid, follow])
header = CardHeader("Component Variations", "Card blocks, Lucide icons, and smooth horizontal carousels")
overviewHeader = InlineHeader("Overview Cards", "Compact KPIs with icon headers")
overviewGrid = OverviewCardBlock([ov1, ov2, ov3], "grid", true)
ov1 = OverviewCardItem("latency", IconText(Icon("zap", "weather"), "info", "m", "Render P95", "GPU frame pass", false, "vertical"), MetricIndicatorInline("1.8 ms", "60 fps budget", { direction: "down", value: 24 }))
ov2 = OverviewCardItem("coverage", IconText(Icon("layers", "layout"), "success", "m", "Catalog Parity", "General components", false, "vertical"), MetricIndicatorInline("82 / 82", "100% covered", { direction: "up", value: 100 }))
ov3 = OverviewCardItem("icons", IconText(Icon("sparkles", "shapes"), "warning", "m", "Lucide Icons", "Embedded SVG", false, "vertical"), MetricIndicatorInline("1,825", "Zero asset setup"))
contextHeader = InlineHeader("Context Cards", "Clickable summaries with category icons")
contextGrid = ContextCardBlock([ctx1, ctx2, ctx3], "grid", true, @ToAssistant("Explore this variation"))
ctx1 = ContextCardItem("charts-ctx", Tag("Charts", Icon("bar-chart-2", "charts"), "sm", "info"), "Bar, Line, Area, Horizontal Bar, Radar, Radial, Stacked, Pie/Donut, and Scatter.", "gray")
ctx2 = ContextCardItem("forms-ctx", Tag("Forms", Icon("calendar", "time"), "sm", "success"), "DatePicker single & range, Chips with icons, OptionCards, Slider, and validation.", "gray")
ctx3 = ContextCardItem("tables-ctx", Tag("Tables", Icon("table", "layout"), "sm", "warning"), "Sortable Table columns plus inline EditableTable cells and EntityList rows.", "gray")
compositeHeader = InlineHeader("Composite Plan Cards", "Rich header, EntityList, TagBlock, and action footer")
compositeGrid = CompositeCardBlock([planPro, planEnt], "grid", true)
planPro = CompositeCardItem("pro", IconText(Icon("rocket", "tools"), "info", "m", "Pro Workspace", "For product teams", true, "horizontal"), [proDesc, proList, proTags], { price: MetricIndicatorWithStrikethrough("$29", "per seat / mo", "$39"), button: Button("Select Pro", @ToAssistant("Select Pro plan"), "primary") })
proDesc = BoldText("text", "Everything for fast native UIs", "Includes live streaming & charts")
proList = EntityList([{ left: "Components", right: "82 standard", rightVariant: "text" }, { left: "Throughput", right: "120 fps", rightVariant: "number" }], "small")
proTags = TagBlock([Tag("GPUI", null, "sm", "info"), Tag("Native", null, "sm", "success")])
planEnt = CompositeCardItem("ent", IconText(Icon("shield", "security"), "success", "m", "Enterprise", "Custom deployment", true, "horizontal"), [entDesc, entList, entTags], { price: BoldText("text", "$79", "per seat / mo"), button: Button("Contact Sales", @ToAssistant("Contact sales for Enterprise"), "secondary") })
entDesc = BoldText("text", "Dedicated security & governance", "SSO, audit trails, custom themes")
entList = EntityList([{ left: "SLA", right: "99.99%", rightVariant: "number" }, { left: "Support", right: "24/7", rightVariant: "text" }], "small")
entTags = TagBlock([Tag("SSO", null, "sm", "neutral"), Tag("Audit", null, "sm", "warning")])
carouselHeader = InlineHeader("Slide Carousel", "Scroll horizontally or step with arrows and indicator dots")
slideCarousel = Carousel([slide1, slide2, slide3, slide4], "card")
slide1 = [IconText(Icon("palette", "design"), "info", "m", "Exact Tokens", "215 OKLCH variables", true, "horizontal"), TextContent("Automatic light and dark contrast mapping across surfaces, borders, and charts.")]
slide2 = [IconText(Icon("code", "development"), "success", "m", "Syntax Highlight", "Syntect powered", true, "horizontal"), CodeBlock("rust", "let theme = OpenUiTheme::dark();\nlet palette = theme.chart.series();")]
slide3 = [IconText(Icon("cpu", "devices"), "warning", "m", "GPU Canvas", "Zero DOM overhead", true, "horizontal"), TextContent("Paths, gridlines, arcs, and hover tooltips paint directly in one canvas pass.")]
slide4 = [IconText(Icon("check-circle", "shapes"), "danger", "m", "Safe & Retained", "NodePath identity", true, "horizontal"), TextContent("Streaming chunks preserve widget state, scroll offsets, and active form focus.")]
visualHeader = InlineHeader("Visual Cards", "Image-first cards with scrim and tags")
visualGrid = VisualCardBlock([vis1, vis2], "carousel", true, @ToAssistant("Inspect visual card"))
vis1 = VisualCardItem(BoldText("text", "Alpine Observatory", "High-altitude design study"), "https://picsum.photos/seed/alpine-observatory/800/480", "", Tag("Architecture", null, "sm", "info"), "Alpine studio")
vis2 = VisualCardItem(BoldText("text", "Kyoto Pavilion", "Timber & warm daylight"), "https://picsum.photos/seed/kyoto-pavilion/800/480", "", Tag("Craft", null, "sm", "success"), "Kyoto pavilion")
follow = FollowUpBlock([FollowUpItem("Show interactive table and date picker")])"#,
    edit_patch: r#"header = CardHeader("Component Variations", "Updated · all 82 standard OpenUI components")"#,
    followups: &[FollowUp {
        trigger: "explore this variation",
        user_text: "Explore this variation",
        source: r#"root = Card([header, body, btn])
header = CardHeader("Variation Details", "Inline Markdown + IconButton")
body = TextCallout("success", "Interactive Card Dispatch", "Clicking any **ContextCard** or **VisualCard** merges its item context into the action payload.")
btn = Buttons([IconButton("refresh", Icon("refresh-cw", "arrows"), @ToAssistant("Show cards and carousel"), "secondary", "medium", "circle"), Button("Back", @ToAssistant("Show variations of cards, carousel, and icons"), "primary")])"#,
    }],
};

const WORKSPACE_DATA: Scenario = Scenario {
    id: "workspace",
    title: "Editable Table, Dates & Chips",
    subtitle: "Inline table cells, DatePicker calendar, EntityList, and IconChips.",
    prompt: "Show interactive table, date picker, and entity list",
    source: r#"$window = "2026-12-11"
root = Card([header, callout, summaryList, tableHeader, roster, formHeader, scheduleForm, tsHeader, tsCode])
header = CardHeader("Release Readiness", "Inline editing, calendar picker, and typed selection")
callout = TextCallout("warning", "Review Before Freeze", "Edit cells directly in the **EditableTable** below, or pick a target date with **DatePicker** before submitting.")
summaryList = EntityList([{ left: "Release Train", right: "v0.2.0-gpui", rightVariant: "text" }, { left: "Open Blockers", right: "0", rightVariant: "number" }, { left: "Test Pass Rate", right: "100%", rightVariant: "number" }], "default", { left: "Metric", right: "Current Status", rightVariant: "text" }, { left: "Updated", right: "Just now", rightVariant: "text" })
tableHeader = InlineHeader("Component Owners", "Click any cell to edit text, role, date, or URL")
roster = EditableTable("owners", [colName, colRole, colTarget, colScore], [row1, row2, row3])
colName = { type: "text", key: "owner", header: "Owner" }
colRole = { type: "select", key: "area", header: "Area", options: [{ value: "charts", label: "Charts" }, { value: "forms", label: "Forms" }, { value: "cards", label: "Cards" }] }
colTarget = { type: "date-single", key: "target", header: "Target Date" }
colScore = { type: "number", key: "items", header: "Components" }
row1 = { id: "1", values: ["Alex Kim", "charts", "2026-12-14", 6] }
row2 = { id: "2", values: ["Maya Lin", "forms", "2026-12-15", 5] }
row3 = { id: "3", values: ["Sam Patel", "cards", "2026-12-16", 10] }
formHeader = InlineHeader("Schedule & Channels", "DatePicker + Icon Chips + OptionCards")
scheduleForm = Form("release-form", formBtns, [dateCtrl, chanCtrl, modeCtrl])
dateCtrl = FormControl("Target Date", DatePicker("releaseDate", "single", { required: true }, $window), "Pick a single release date")
chanCtrl = FormControl("Notify Channels", Chips("channels", [chSlack, chMail, chGit], null, "multiple"), "Select one or more channels")
chSlack = ChipItem("slack", "Slack", Icon("message-square", "communication"))
chMail = ChipItem("email", "Email", Icon("mail", "mail"))
chGit = ChipItem("github", "GitHub", Icon("git-branch", "development"))
modeCtrl = FormControl("Rollout Mode", OptionCards("rollout", "single", [optCanary, optFull]), "Choose deployment strategy")
optCanary = OptionCard("canary", "Canary First", "10% traffic for 24h", Icon("shield", "security"))
optFull = OptionCard("full", "Full Rollout", "Immediate global release", Icon("rocket", "tools"))
formBtns = Buttons([Button("Save Schedule", @ToAssistant("Confirm release schedule"), "primary")])
tsHeader = InlineHeader("Reference TypeScript Snippet", "Highlighted TypeScript code block")
tsCode = CodeBlock("ts", "export interface ReleasePlan {\n  version: string;\n  targetDate: string;\n  canary: boolean;\n}\n\nconst plan: ReleasePlan = { version: \"0.2.0\", targetDate: \"2026-12-14\", canary: true };")"#,
    edit_patch: r#"callout = TextCallout("success", "Freeze Approved", "All **EditableTable** checks passed and **DatePicker** target is locked.")"#,
    followups: &[FollowUp {
        trigger: "confirm release schedule",
        user_text: "Confirm release schedule",
        source: r#"root = Card([header, note])
header = CardHeader("Schedule Saved", "Release window updated")
note = TextCallout("success", "Confirmed", "Target date and notification channels were **saved** cleanly.")"#,
    }],
};

/// A calm response for free text in demo mode.
pub const FALLBACK: &str = r#"root = Card([header, body, hint])
header = CardHeader("Demo conversation", "Scripted responses · zero API key")
body = TextContent("This thread is replaying a scripted conversation. The four examples below are fully interactive — buttons, forms, charts, and streaming all work offline.")
hint = FollowUpBlock([h1, h2, h3])
h1 = FollowUpItem("Weekend in Tokyo")
h2 = FollowUpItem("Q4 revenue dashboard")
h3 = FollowUpItem("Compare Rust GUI frameworks")"#;

impl Scenario {
    /// Finds the first follow-up whose trigger appears in `text`.
    pub fn follow_up_for(&self, text: &str) -> Option<&FollowUp> {
        let needle = normalize(text);
        self.followups
            .iter()
            .find(|follow| needle.contains(&normalize(follow.trigger)))
    }

    /// Finds a scenario by title or prompt (case-insensitive).
    pub fn by_name(text: &str) -> Option<&'static Scenario> {
        let needle = normalize(text);
        SCENARIOS.iter().find(|scenario| {
            needle.contains(&normalize(scenario.title))
                || normalize(scenario.title).contains(&needle)
                || needle == normalize(scenario.prompt)
        })
    }
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .replace('’', "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits a scripted transcript into streaming-sized chunks on char
/// boundaries. The chunk sizes vary slightly so the replay feels alive.
pub fn split_chunks(text: &str) -> Vec<String> {
    let sizes = [14_usize, 22, 9, 18, 12, 26, 7];
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut count = 0_usize;
    let mut limit = sizes[0];
    for character in text.chars() {
        current.push(character);
        count += 1;
        if count >= limit {
            chunks.push(std::mem::take(&mut current));
            count = 0;
            limit = sizes[chunks.len() % sizes.len()];
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// The demo transcript delay between chunks for a speed setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    /// Half speed.
    Half,
    /// Normal speed.
    #[default]
    Normal,
    /// Triple speed.
    Triple,
    /// Push everything in one update.
    Instant,
}

impl Speed {
    /// The label shown in the composer.
    pub fn label(self) -> &'static str {
        match self {
            Self::Half => "0.5×",
            Self::Normal => "1×",
            Self::Triple => "3×",
            Self::Instant => "Instant",
        }
    }

    /// The next speed in the cycle.
    pub fn next(self) -> Self {
        match self {
            Self::Half => Self::Normal,
            Self::Normal => Self::Triple,
            Self::Triple => Self::Instant,
            Self::Instant => Self::Half,
        }
    }

    /// The delay between chunks.
    pub fn chunk_delay(self) -> std::time::Duration {
        match self {
            Self::Half => std::time::Duration::from_millis(38),
            Self::Normal => std::time::Duration::from_millis(18),
            Self::Triple => std::time::Duration::from_millis(6),
            Self::Instant => std::time::Duration::ZERO,
        }
    }
}

/// Builds a dynamic offsite summary from a submitted form payload.
pub fn offsite_summary(form_state: &Value) -> String {
    let text = |name: &str| {
        form_state
            .as_object()
            .and_then(|object| object.get(name))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let team = {
        let value = text("team");
        if value.is_empty() {
            "the team".to_owned()
        } else {
            escape(&value)
        }
    };
    let month = match text("month").as_str() {
        "may" => "May",
        "jun" => "June",
        "sep" => "September",
        _ => "a workable month",
    };
    let length = match text("days").as_str() {
        "one" => "one day",
        "two" => "two days",
        _ => "two days",
    };
    let size = form_state
        .as_object()
        .and_then(|object| object.get("size"))
        .and_then(Value::as_array)
        .and_then(|values| values.first())
        .and_then(|value| match value {
            Value::Number(number) => Some(*number),
            _ => None,
        })
        .unwrap_or(12.0);
    let diet = form_state
        .as_object()
        .and_then(|object| object.get("diet"))
        .and_then(Value::as_object)
        .map(|object| {
            let mut names = Vec::new();
            if object.get("veg").and_then(Value::as_bool).unwrap_or(false) {
                names.push("vegetarian");
            }
            if object.get("gf").and_then(Value::as_bool).unwrap_or(false) {
                names.push("gluten-free");
            }
            names
        })
        .unwrap_or_default();
    let diet = if diet.is_empty() {
        "No dietary constraints noted".to_owned()
    } else {
        format!("Catering: {}", diet.join(" and "))
    };
    format!(
        r#"root = Card([header, intro, details, budget, note])
header = CardHeader("Offsite brief", "Built from the form you just submitted")
intro = TextContent("Here is the shape I would plan for {team}. Keep it close: one venue, one night, and a loose agenda with long lunches.")
details = ListBlock([d1, d2, d3, d4])
d1 = ListItem("Team", "{team}")
d2 = ListItem("When", "{month} · {length}")
d3 = ListItem("Headcount", "{size:.0} people")
d4 = ListItem("Catering", "{diet}")
budget = Stack([venueMetric, foodMetric, stayMetric], "row", "m")
venueMetric = MetricIndicatorInline("$2,400", "Venue + meeting room")
foodMetric = MetricIndicatorInline("${food}", "Food")
stayMetric = MetricIndicatorInline("${stay}", "One night")
note = TextContent("Tell me what to change — budget, distance, or the balance between working and walking — and I will tighten the plan.")"#,
        team = team,
        month = month,
        length = length,
        size = size,
        diet = escape(&diet),
        food = (size * 95.0) as i64,
        stay = (size * 240.0) as i64,
    )
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_reassemble_and_stay_on_char_boundaries() {
        for scenario in SCENARIOS {
            let chunks = split_chunks(scenario.source);
            assert!(!chunks.is_empty());
            let mut joined = String::new();
            for chunk in &chunks {
                assert!(!chunk.is_empty());
                joined.push_str(chunk);
            }
            assert_eq!(joined, scenario.source);
        }
    }

    #[test]
    fn chunks_handle_multibyte_text() {
        let text = "Tokyo · 東京 · naïve";
        let chunks = split_chunks(text);
        let joined = chunks.concat();
        assert_eq!(joined, text);
        for chunk in chunks {
            assert!(std::str::from_utf8(chunk.as_bytes()).is_ok());
        }
    }

    #[test]
    fn followups_match_case_insensitively() {
        let scenario = &SCENARIOS[0];
        assert!(
            scenario
                .follow_up_for("MAKE THE TOKYO WEEKEND LEANER")
                .is_some()
        );
        assert!(scenario.follow_up_for("unrelated").is_none());
    }

    #[test]
    fn scenarios_are_findable_by_title() {
        assert_eq!(
            Scenario::by_name("weekend in tokyo").map(|s| s.id),
            Some("tokyo")
        );
        assert_eq!(
            Scenario::by_name("Q4 Revenue Dashboard").map(|s| s.id),
            Some("revenue")
        );
    }

    #[test]
    fn offsite_summary_interpolates_state() {
        let state = Value::from_serde_json(&serde_json::json!({
            "team": "Platform",
            "month": "sep",
            "days": "two",
            "size": [14],
            "diet": { "veg": true, "gf": false }
        }));
        let source = offsite_summary(&state);
        assert!(source.contains("Platform"));
        assert!(source.contains("September"));
        assert!(source.contains("14 people"));
        assert!(source.contains("vegetarian"));
        assert!(!source.contains("gluten-free"));
    }
}
