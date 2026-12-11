use openui_gpui::OpenUIComponent;

#[derive(OpenUIComponent)]
struct Broken {
    label: String,
    count: Option<f64>,
    subtitle: String,
}

fn main() {}
