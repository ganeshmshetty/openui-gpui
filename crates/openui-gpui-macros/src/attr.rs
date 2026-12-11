//! `#[openui(...)]` attribute parsing.
//!
//! One parser serves every derive. Each derive then checks the options that do
//! not apply to it and reports them on the declaration, so a typo never passes
//! silently.

use std::collections::HashSet;

use proc_macro2::Span;
use syn::parse::Parse;
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, LitStr, Token, Type, parenthesized};

/// The parsed contents of every `#[openui(...)]` attribute on one item.
#[derive(Default)]
pub(crate) struct OpenUiAttr {
    /// `name = "..."`: the wire name of a type or prop.
    pub name: Option<LitStr>,
    /// `rename = "..."`: the wire value of an enum variant.
    pub rename: Option<LitStr>,
    /// `description = "..."`: an explicit description override.
    pub description: Option<LitStr>,
    /// `default = <expr>`: the schema constant default.
    pub default: Option<Expr>,
    /// `skip`: the field is not a prop.
    pub skip: bool,
    /// `inline`: write the model inline.
    pub inline: bool,
    /// `integer`: the choice enum uses integer wire values.
    pub integer: bool,
    /// `returns = <type>`: a function or tool return type.
    pub returns: Option<Type>,
    /// `actions(A, B)`: a restricted action union.
    pub actions: Option<Vec<Type>>,
    /// Spans used for duplicate reporting.
    spans: Vec<(String, Span)>,
}

impl OpenUiAttr {
    /// Parses the `openui` attributes on `attrs`.
    pub(crate) fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut parsed = Self::default();
        let mut seen: HashSet<String> = HashSet::new();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("openui")) {
            attr.parse_nested_meta(|meta| {
                let Some(ident) = meta.path.get_ident() else {
                    return Err(meta.error("openui attributes take a single identifier"));
                };
                let key = ident.to_string();
                if !seen.insert(key.clone()) {
                    return Err(meta.error(format!("duplicate `{key}` in #[openui(...)]")));
                }
                parsed.spans.push((key.clone(), ident.span()));
                match key.as_str() {
                    "name" => parsed.name = Some(meta.value()?.parse()?),
                    "rename" => parsed.rename = Some(meta.value()?.parse()?),
                    "description" => parsed.description = Some(meta.value()?.parse()?),
                    "default" => parsed.default = Some(meta.value()?.parse()?),
                    "returns" => parsed.returns = Some(meta.value()?.parse()?),
                    "skip" => {
                        require_flag(&meta)?;
                        parsed.skip = true;
                    }
                    "inline" => {
                        require_flag(&meta)?;
                        parsed.inline = true;
                    }
                    "integer" => {
                        require_flag(&meta)?;
                        parsed.integer = true;
                    }
                    "actions" => {
                        let content;
                        parenthesized!(content in meta.input);
                        let types: Punctuated<Type, Token![,]> =
                            content.parse_terminated(Type::parse, Token![,])?;
                        if types.is_empty() {
                            return Err(meta.error("`actions(...)` needs at least one action type"));
                        }
                        parsed.actions = Some(types.into_iter().collect());
                    }
                    _ => {
                        return Err(meta.error(
                            "unknown openui attribute; expected name, rename, description, \
                             default, skip, inline, integer, returns, or actions",
                        ));
                    }
                }
                Ok(())
            })?;
        }
        Ok(parsed)
    }

    /// The span of the first `key` occurrence, when present.
    pub(crate) fn span_of(&self, key: &str) -> Option<Span> {
        self.spans
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, span)| *span)
    }

    /// Rejects options this derive does not use.
    pub(crate) fn reject(&self, keys: &[&str], owner: &str) -> syn::Result<()> {
        for key in keys {
            if let Some(span) = self.span_of(key) {
                return Err(syn::Error::new(
                    span,
                    format!("`{key}` is not valid on {owner}"),
                ));
            }
        }
        Ok(())
    }
}

fn require_flag(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.is_empty() {
        Ok(())
    } else {
        Err(meta.error("this openui option takes no value"))
    }
}
