//! Naming and documentation helpers shared by the derives.

use syn::{Attribute, Expr, ExprLit, Lit, Meta};

/// Names a component, function, or action may not use.
pub(crate) const RESERVED_NAMES: &[&str] = &[
    "true",
    "false",
    "null",
    "Query",
    "Mutation",
    "Action",
    "Count",
    "First",
    "Last",
    "Sum",
    "Avg",
    "Min",
    "Max",
    "Sort",
    "Filter",
    "Round",
    "Abs",
    "Floor",
    "Ceil",
    "Each",
    "Run",
    "ToAssistant",
    "OpenUrl",
    "Set",
    "Reset",
    "ActionExpression",
];

/// The `///` doc text, joined and trimmed; `None` when empty.
pub(crate) fn doc_text(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("doc")) {
        let Meta::NameValue(name_value) = &attr.meta else {
            continue;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = &name_value.value
        else {
            continue;
        };
        lines.push(text.value().trim().to_owned());
    }
    let text = lines.join("\n").trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}

/// A Rust identifier without the raw-identifier prefix.
pub(crate) fn unraw(ident: &syn::Ident) -> String {
    ident.to_string().trim_start_matches("r#").to_owned()
}

/// `SearchFlights` -> `search_flights`; acronym runs stay together.
pub(crate) fn to_snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (index, character) in chars.iter().enumerate() {
        if character.is_ascii_uppercase() {
            let previous_is_lower = index > 0 && chars[index - 1].is_ascii_lowercase();
            let previous_is_digit = index > 0 && chars[index - 1].is_ascii_digit();
            let next_is_lower = chars
                .get(index + 1)
                .is_some_and(|next| next.is_ascii_lowercase());
            if index > 0 && (previous_is_lower || previous_is_digit || next_is_lower) {
                out.push('_');
            }
            out.push(character.to_ascii_lowercase());
        } else {
            out.push(*character);
        }
    }
    out
}

/// The language identifier rule `[A-Za-z_][A-Za-z0-9_]*`.
pub(crate) fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// A prop wire name must be a language identifier.
pub(crate) fn validate_prop_name(name: &str, owner: &str) -> syn::Result<()> {
    if is_identifier(name) {
        Ok(())
    } else {
        Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!(
                "`{name}` is not a valid OpenUI prop name for {owner}: use a letter or `_`, \
                 then letters, digits or `_`"
            ),
        ))
    }
}

/// A component, model, function, or action name: identifier, uppercase first.
pub(crate) fn validate_type_name(name: &str, kind: &str, check_reserved: bool) -> syn::Result<()> {
    if !is_identifier(name) {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!(
                "`{name}` is not a valid OpenUI {kind} name: use a letter or `_`, then \
                 letters, digits or `_`"
            ),
        ));
    }
    if !name
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_uppercase())
    {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!("an OpenUI {kind} name must start with an uppercase letter: `{name}`"),
        ));
    }
    if check_reserved && RESERVED_NAMES.contains(&name) {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!("`{name}` is a reserved or built-in OpenUI name; a {kind} cannot use it"),
        ));
    }
    Ok(())
}

/// A tool name: lowercase snake_case, optionally with `.` or `-`.
pub(crate) fn validate_tool_name(name: &str) -> syn::Result<()> {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            "a tool name cannot be empty",
        ));
    };
    let rest_ok = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')
    });
    if (first.is_ascii_lowercase() || first == b'_') && rest_ok {
        Ok(())
    } else {
        Err(syn::Error::new(
            proc_macro2::Span::call_site(),
            format!(
                "`{name}` is not a valid tool name: use lowercase letters, digits, `_`, `.` \
                 or `-`, starting with a lowercase letter or `_`"
            ),
        ))
    }
}
