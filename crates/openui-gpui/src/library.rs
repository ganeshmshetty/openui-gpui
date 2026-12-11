//! The renderable OpenUI library: schemas plus GPUI component renderers.
//!
//! [`OpenUiLibrary`] wraps a validated core [`Library`] and pairs each
//! component name with a renderer. The builder accepts both typed components
//! (via [`OpenUiComponentSchema`], which decode their props before rendering)
//! and dynamic schema-only components (via [`ComponentSpec`]) that read the raw
//! [`ElementNode`] props.
//!
//! ```no_run
//! use std::sync::Arc;
//! use gpui::{AnyElement, App, Window, div, prelude::*};
//! use openui_gpui::{OpenUiLibrary, RenderScope};
//! use openui_gpui::typed::{ComponentSpec, TypedProp, typed_schema};
//!
//! let library: Arc<OpenUiLibrary> = OpenUiLibrary::builder()
//!     .id("example")
//!     .component_spec(
//!         ComponentSpec::new(
//!             "Note",
//!             None,
//!             vec![TypedProp::new("text", typed_schema("string"), "string")],
//!         ),
//!         |element, _scope, _window, _cx| {
//!             let text = element
//!                 .props
//!                 .get("text")
//!                 .and_then(|value| value.as_str())
//!                 .unwrap_or_default()
//!                 .to_owned();
//!             div().child(text).into_any_element()
//!         },
//!     )
//!     .build()
//!     .expect("valid library");
//! ```

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Window, div};

use openui_gpui_core::error::OpenUiLibraryError;
use openui_gpui_core::library::{Library, LibrarySpec};
use openui_gpui_core::ordered::{OrderedJson, OrderedObject};
use openui_gpui_core::prompt::PromptOptions;
use openui_gpui_core::types::{ElementNode, Value};

use crate::render::RenderScope;
use crate::typed::{
    ComponentSpec, OpenUiActionSchema, OpenUiComponentSchema, OpenUiFunctionSchema,
    OpenUiModelSchema, OpenUiToolSchema, TypedLibrary,
};

/// A component renderer.
///
/// The renderer receives the evaluated element, the node's [`RenderScope`], and
/// the current window/app. It must return an [`AnyElement`].
///
/// This trait is implemented for every matching `Fn`:
///
/// ```text
/// Fn(&ElementNode, &mut RenderScope<'_>, &mut Window, &mut App) -> AnyElement
/// ```
pub trait ComponentRenderer: 'static {
    /// Renders one materialized component.
    fn render(
        &self,
        element: &ElementNode,
        scope: &mut RenderScope<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

impl<F> ComponentRenderer for F
where
    F: for<'e, 's> Fn(&'e ElementNode, &mut RenderScope<'s>, &mut Window, &mut App) -> AnyElement
        + 'static,
{
    fn render(
        &self,
        element: &ElementNode,
        scope: &mut RenderScope<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self(element, scope, window, cx)
    }
}

struct TypedComponentRenderer<T, F> {
    render: F,
    marker: PhantomData<fn() -> T>,
}

impl<T, F> ComponentRenderer for TypedComponentRenderer<T, F>
where
    T: OpenUiComponentSchema + 'static,
    F: for<'s> Fn(&T, &mut RenderScope<'s>, &mut Window, &mut App) -> AnyElement + 'static,
{
    fn render(
        &self,
        element: &ElementNode,
        scope: &mut RenderScope<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match T::component_from_props(&element.props) {
            Ok(props) => (self.render)(&props, scope, window, cx),
            Err(error) => {
                scope.record_render_error(T::openui_name(), error.to_string());
                div().into_any_element()
            }
        }
    }
}

/// A validated OpenUI library plus its GPUI renderers.
pub struct OpenUiLibrary {
    library: Arc<Library>,
    renderers: HashMap<String, Arc<dyn ComponentRenderer>>,
}

impl std::fmt::Debug for OpenUiLibrary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenUiLibrary")
            .field("id", &self.library.id())
            .field("version", &self.library.version())
            .field("root", &self.library.root())
            .field("components", &self.library.component_names())
            .finish()
    }
}

impl OpenUiLibrary {
    /// Starts a library builder.
    pub fn builder() -> OpenUiLibraryBuilder {
        OpenUiLibraryBuilder::default()
    }

    /// Builds directly from a core library and a renderer map.
    ///
    /// Most callers use [`OpenUiLibrary::builder`] instead.
    pub fn from_parts(
        library: Arc<Library>,
        renderers: HashMap<String, Arc<dyn ComponentRenderer>>,
    ) -> Self {
        Self { library, renderers }
    }

    /// The validated core library.
    pub fn library(&self) -> &Arc<Library> {
        &self.library
    }

    /// The validated library spec.
    pub fn spec(&self) -> &LibrarySpec {
        self.library.spec()
    }

    /// The library id, when declared.
    pub fn id(&self) -> Option<&str> {
        self.library.id()
    }

    /// The library version, when declared.
    pub fn version(&self) -> Option<&str> {
        self.library.version()
    }

    /// The root component name, when declared.
    pub fn root(&self) -> Option<&str> {
        self.library.root()
    }

    /// The registered component names in declaration order.
    pub fn component_names(&self) -> &[String] {
        self.library.component_names()
    }

    /// The registered renderer for a component name.
    pub fn renderer(&self, component: &str) -> Option<&Arc<dyn ComponentRenderer>> {
        self.renderers.get(component)
    }

    /// The library spec as compact JSON.
    pub fn to_spec_json(&self) -> String {
        self.library.to_spec_json()
    }

    /// The deterministic system prompt for this library.
    pub fn prompt(&self, options: &PromptOptions) -> String {
        self.library.prompt(options)
    }

    /// Renders a materialized element, dispatching on its component name.
    ///
    /// Unknown components render a subtle diagnostic instead of failing, so a
    /// partially streamed or stale tree never panics.
    pub fn render(
        &self,
        element: &ElementNode,
        scope: &mut RenderScope<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let previous_form = if element.type_name.as_ref() == "Form" {
            let name = element
                .props
                .get("name")
                .and_then(Value::as_str)
                .map(Arc::from);
            let previous = scope.form_name.clone();
            if name.is_some() {
                scope.form_name = name;
            }
            Some(previous)
        } else {
            None
        };

        let output = match self.renderers.get(element.type_name.as_ref()) {
            Some(renderer) => renderer.render(element, scope, window, cx),
            None => unknown_component(element),
        };

        if let Some(previous) = previous_form {
            scope.form_name = previous;
        }
        output
    }

    /// Renders a shared root element.
    pub fn render_root(
        &self,
        element: &Arc<ElementNode>,
        scope: &mut RenderScope<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.render(element.as_ref(), scope, window, cx)
    }

    /// Returns a cloned library with a custom or overridden renderer for an
    /// existing component name.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn with_renderer<F>(&self, name: impl Into<String>, render: F) -> Arc<OpenUiLibrary>
    where
        F: for<'e, 's> Fn(
                &'e ElementNode,
                &mut RenderScope<'s>,
                &mut Window,
                &mut App,
            ) -> AnyElement
            + 'static,
    {
        let mut renderers = self.renderers.clone();
        renderers.insert(name.into(), Arc::new(render));
        Arc::new(OpenUiLibrary {
            library: Arc::clone(&self.library),
            renderers,
        })
    }

    /// Returns a new library that extends this library with additional
    /// schema-only components and renderers.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn extend(
        &self,
        additions: Vec<(ComponentSpec, Arc<dyn ComponentRenderer>)>,
    ) -> Result<Arc<OpenUiLibrary>, OpenUiLibraryError> {
        let mut specs = Vec::with_capacity(additions.len());
        let mut renderers = self.renderers.clone();
        for (spec, renderer) in additions {
            if renderers.contains_key(&spec.name) {
                return Err(OpenUiLibraryError::DuplicateComponent { name: spec.name });
            }
            renderers.insert(spec.name.clone(), renderer);
            specs.push(spec);
        }
        let json = inject_dynamic_components(self.library.spec().to_ordered_json(), &specs)?;
        let library = Library::from_ordered_json(&json)?;
        Ok(Arc::new(OpenUiLibrary {
            library: Arc::new(library),
            renderers,
        }))
    }
}

fn unknown_component(element: &ElementNode) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(gpui::rgb(0xd8d8d8))
        .text_xs()
        .text_color(gpui::rgb(0x8a8a8a))
        .child(format!("Unknown component: {}", element.type_name))
        .into_any_element()
}

/// Builder for [`OpenUiLibrary`].
///
/// Typed and dynamic component registrations can be mixed. Methods consume and
/// return the builder, so registrations chain.
#[derive(Default)]
pub struct OpenUiLibraryBuilder {
    typed: TypedLibrary,
    dynamic: Vec<ComponentSpec>,
    renderers: HashMap<String, Arc<dyn ComponentRenderer>>,
    duplicate_component: Option<String>,
}

impl OpenUiLibraryBuilder {
    /// Sets the library id.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.id(id);
        self
    }

    /// Sets the library version (host metadata; `toSpec` does not emit it).
    pub fn version(mut self, version: impl Into<String>) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.version(version);
        self
    }

    /// Registers the root component and its typed renderer.
    ///
    /// The typed renderer decodes the element props into `T` and calls
    /// `render(&T, scope, window, cx)`. Decode failures render an empty element
    /// and record a render error on the view.
    pub fn root<T, F>(self, render: F) -> Self
    where
        T: OpenUiComponentSchema + 'static,
        F: for<'s> Fn(&T, &mut RenderScope<'s>, &mut Window, &mut App) -> AnyElement + 'static,
    {
        self.register_typed::<T, F>(render, true)
    }

    /// Sets the root component by name for a schema-only component.
    pub fn root_name(mut self, name: impl Into<String>) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.root_name(name);
        self
    }

    /// Registers a typed component and its renderer.
    pub fn component<T, F>(self, render: F) -> Self
    where
        T: OpenUiComponentSchema + 'static,
        F: for<'s> Fn(&T, &mut RenderScope<'s>, &mut Window, &mut App) -> AnyElement + 'static,
    {
        self.register_typed::<T, F>(render, false)
    }

    /// Registers a named model (data type) with no renderer.
    pub fn model<T: OpenUiModelSchema>(mut self) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.model::<T>();
        self
    }

    /// Registers a schema-only component with a raw renderer.
    ///
    /// Use this for UI components built at runtime (for example from a widget
    /// registry) that read props directly instead of decoding a Rust struct.
    pub fn component_spec<F>(mut self, spec: ComponentSpec, render: F) -> Self
    where
        F: for<'e, 's> Fn(
                &'e ElementNode,
                &mut RenderScope<'s>,
                &mut Window,
                &mut App,
            ) -> AnyElement
            + 'static,
    {
        if self.renderers.contains_key(&spec.name) {
            if self.duplicate_component.is_none() {
                self.duplicate_component = Some(spec.name.clone());
            }
        } else {
            self.dynamic.push(spec.clone());
        }
        self.renderers.insert(spec.name, Arc::new(render));
        self
    }

    /// Adds a component group (name, component names, prompt notes).
    pub fn group(
        mut self,
        name: impl Into<String>,
        components: impl IntoIterator<Item = impl Into<String>>,
        notes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.group(name, components, notes);
        self
    }

    /// Registers a pure library function.
    pub fn function<T: OpenUiFunctionSchema>(mut self) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.function::<T>();
        self
    }

    /// Registers a custom host-handled action.
    pub fn action<T: OpenUiActionSchema>(mut self) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.action::<T>();
        self
    }

    /// Registers a typed tool declaration.
    pub fn tool<T: OpenUiToolSchema>(mut self) -> Self {
        let typed = std::mem::take(&mut self.typed);
        self.typed = typed.tool::<T>();
        self
    }

    /// Builds and validates the library.
    ///
    /// The library is returned behind an `Arc` as required by the integration
    /// contract; GPUI renderers are main-thread closures, so the library is
    /// deliberately not `Send`.
    #[allow(clippy::arc_with_non_send_sync)]
    pub fn build(self) -> Result<Arc<OpenUiLibrary>, OpenUiLibraryError> {
        if let Some(name) = self.duplicate_component {
            return Err(OpenUiLibraryError::DuplicateComponent { name });
        }
        let json = self.typed.to_ordered_json();
        let json = inject_dynamic_components(json, &self.dynamic)?;
        let library = Library::from_ordered_json(&json)?;
        Ok(Arc::new(OpenUiLibrary {
            library: Arc::new(library),
            renderers: self.renderers,
        }))
    }

    fn register_typed<T, F>(mut self, render: F, root: bool) -> Self
    where
        T: OpenUiComponentSchema + 'static,
        F: for<'s> Fn(&T, &mut RenderScope<'s>, &mut Window, &mut App) -> AnyElement + 'static,
    {
        let typed = std::mem::take(&mut self.typed);
        self.typed = if root {
            typed.root::<T>()
        } else {
            typed.component::<T>()
        };
        self.renderers.insert(
            T::openui_name().to_owned(),
            Arc::new(TypedComponentRenderer::<T, F> {
                render,
                marker: PhantomData,
            }),
        );
        self
    }
}

fn invalid_library(message: impl Into<String>) -> OpenUiLibraryError {
    OpenUiLibraryError::InvalidSchema {
        message: message.into(),
    }
}

/// Adds schema-only components to an assembled `TypedLibrary` JSON document.
fn inject_dynamic_components(
    mut json: OrderedJson,
    specs: &[ComponentSpec],
) -> Result<OrderedJson, OpenUiLibraryError> {
    if specs.is_empty() {
        return Ok(json);
    }
    for spec in specs {
        if json
            .get("components")
            .and_then(|components| components.get(&spec.name))
            .is_some()
        {
            return Err(OpenUiLibraryError::DuplicateComponent {
                name: spec.name.clone(),
            });
        }
    }

    {
        let top = json
            .as_object_mut()
            .ok_or_else(|| invalid_library("library JSON must be an object"))?;
        let components = top
            .get_mut("components")
            .ok_or_else(|| invalid_library("library.components is missing"))?
            .as_object_mut()
            .ok_or_else(|| invalid_library("library.components must be an object"))?;
        for spec in specs {
            let mut entry = OrderedObject::with_capacity(2);
            entry.insert("signature", OrderedJson::String(spec.signature.clone()));
            if let Some(description) = &spec.description {
                entry.insert("description", OrderedJson::String(description.clone()));
            }
            components.insert(spec.name.clone(), OrderedJson::Object(entry));
        }
    }

    let top = json
        .as_object_mut()
        .ok_or_else(|| invalid_library("library JSON must be an object"))?;
    let schema = top
        .get_mut("schema")
        .ok_or_else(|| invalid_library("library.schema is missing"))?
        .as_object_mut()
        .ok_or_else(|| invalid_library("library.schema must be an object"))?;

    for spec in specs {
        let mut definition = OrderedObject::new();
        if let Some(object) = spec.schema().as_object() {
            for (key, value) in object.iter() {
                definition.insert(key, value.clone());
            }
        }
        {
            let defs = schema
                .get_mut("$defs")
                .ok_or_else(|| invalid_library("library.schema.$defs is missing"))?
                .as_object_mut()
                .ok_or_else(|| invalid_library("library.schema.$defs must be an object"))?;
            defs.insert(spec.name.clone(), OrderedJson::Object(definition));
        }
        {
            let properties = schema
                .get_mut("properties")
                .ok_or_else(|| invalid_library("library.schema.properties is missing"))?
                .as_object_mut()
                .ok_or_else(|| invalid_library("library.schema.properties must be an object"))?;
            let mut reference = OrderedObject::with_capacity(1);
            reference.insert(
                "$ref",
                OrderedJson::String(format!("#/$defs/{}", spec.name)),
            );
            properties.insert(spec.name.clone(), OrderedJson::Object(reference));
        }
        match schema.get_mut("required") {
            Some(OrderedJson::Array(required)) => {
                required.push(OrderedJson::String(spec.name.clone()));
            }
            Some(_) => {
                return Err(invalid_library("library.schema.required must be an array"));
            }
            None => {
                schema.insert(
                    "required",
                    OrderedJson::Array(vec![OrderedJson::String(spec.name.clone())]),
                );
            }
        }
    }

    Ok(json)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{div, prelude::*};
    use openui_gpui_core::error::OpenUiLibraryError;

    use super::{ComponentRenderer, OpenUiLibrary};
    use crate::typed::{ComponentSpec, TypedProp, typed_schema};

    fn empty_renderer(
        _element: &crate::ElementNode,
        _scope: &mut crate::RenderScope<'_>,
        _window: &mut gpui::Window,
        _cx: &mut gpui::App,
    ) -> gpui::AnyElement {
        div().into_any_element()
    }

    fn badge_spec(name: &str) -> ComponentSpec {
        ComponentSpec::new(
            name,
            None,
            vec![TypedProp::new("label", typed_schema("string"), "string")],
        )
    }

    #[test]
    fn duplicate_component_spec_returns_error() {
        let result = OpenUiLibrary::builder()
            .id("dup-test")
            .component_spec(badge_spec("Badge"), |_, _, _, _| div().into_any_element())
            .component_spec(badge_spec("Badge"), |_, _, _, _| div().into_any_element())
            .build();
        assert!(matches!(
            result,
            Err(OpenUiLibraryError::DuplicateComponent { name }) if name == "Badge"
        ));
    }

    #[test]
    fn extend_adds_components_and_rejects_duplicates() {
        let base = OpenUiLibrary::builder()
            .id("extend-test")
            .component_spec(badge_spec("Badge"), |_, _, _, _| div().into_any_element())
            .build()
            .expect("base builds");

        let custom_renderer: Arc<dyn ComponentRenderer> = Arc::new(empty_renderer);
        let extended = base
            .extend(vec![(badge_spec("Chip"), Arc::clone(&custom_renderer))])
            .expect("extend succeeds");
        assert!(extended.renderer("Badge").is_some());
        assert!(extended.renderer("Chip").is_some());

        let dup = extended.extend(vec![(badge_spec("Badge"), custom_renderer)]);
        assert!(matches!(
            dup,
            Err(OpenUiLibraryError::DuplicateComponent { name }) if name == "Badge"
        ));
    }
}
