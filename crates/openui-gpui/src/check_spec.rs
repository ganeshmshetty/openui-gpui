//! `check_spec`: snapshot and verify a library's `LibrarySpec` JSON.
//!
//! Behavior:
//!
//! - when the spec file is missing, write it;
//! - when `OPENUI_UPDATE_SPEC` is set to anything but `""`, `"0"`, or
//!   `"false"`, rewrite it;
//! - otherwise compare and fail with a readable difference.
//!
//! ```no_run
//! # fn example(library: &openui_gpui::OpenUiLibrary) -> Result<(), openui_gpui::SpecCheckError> {
//! openui_gpui::check_spec(library, "tests")?;
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use crate::library::OpenUiLibrary;

/// The file name written into a directory path.
pub const SPEC_FILE_NAME: &str = "openui-spec.json";

/// An environment variable that forces the spec file to be rewritten.
pub const UPDATE_SPEC_ENV: &str = "OPENUI_UPDATE_SPEC";

/// A spec comparison failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecCheckError {
    /// The spec file that was compared.
    pub path: PathBuf,
    /// The human-readable difference.
    pub message: String,
}

impl SpecCheckError {
    /// Creates a comparison failure.
    pub fn new(path: impl Into<PathBuf>, message: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            message: message.into(),
        }
    }

    /// Creates an I/O failure.
    pub fn io(path: impl Into<PathBuf>, error: &std::io::Error) -> Self {
        Self::new(path, error.to_string())
    }
}

impl fmt::Display for SpecCheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "OpenUI spec at {} is out of date: {}",
            self.path.display(),
            self.message
        )
    }
}

impl std::error::Error for SpecCheckError {}

/// Verifies (or writes) `openui-spec.json` for a library.
///
/// `path` may be a directory (the spec is written inside it) or an explicit
/// file path. Returns `Ok(())` when the file was just written or already
/// matches.
pub fn check_spec(library: &OpenUiLibrary, path: impl AsRef<Path>) -> Result<(), SpecCheckError> {
    let path = resolve_spec_path(path.as_ref());
    let expected = library.to_spec_json();

    if update_requested(std::env::var(UPDATE_SPEC_ENV).ok().as_deref()) {
        return write_spec(&path, &expected);
    }

    match fs::read_to_string(&path) {
        Ok(existing) => {
            if existing == expected_file(&expected) {
                return Ok(());
            }
            Err(SpecCheckError::new(
                path,
                describe_difference(&existing, &expected),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => write_spec(&path, &expected),
        Err(error) => Err(SpecCheckError::io(path, &error)),
    }
}

/// Whether `OPENUI_UPDATE_SPEC` asks for a rewrite.
///
/// Mirrors the reference: any value except `""`, `"0"`, and `"false"` updates.
fn update_requested(value: Option<&str>) -> bool {
    value.is_some_and(|value| !["", "0", "false"].contains(&value))
}

/// The exact file contents `check_spec` writes and compares against.
fn expected_file(spec_json: &str) -> String {
    format!("{spec_json}\n")
}

fn resolve_spec_path(path: &Path) -> PathBuf {
    let looks_like_file = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
    if looks_like_file || path.is_file() {
        path.to_path_buf()
    } else {
        path.join(SPEC_FILE_NAME)
    }
}

fn write_spec(path: &Path, contents: &str) -> Result<(), SpecCheckError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = fs::create_dir_all(parent)
    {
        return Err(SpecCheckError::io(path, &error));
    }
    fs::write(path, expected_file(contents)).map_err(|error| SpecCheckError::io(path, &error))
}

fn describe_difference(existing: &str, expected: &str) -> String {
    let existing_lines: Vec<&str> = existing.lines().collect();
    let expected_lines: Vec<&str> = expected.lines().collect();
    let mut rows = Vec::new();
    let mut index = 0;
    while index < existing_lines.len() || index < expected_lines.len() {
        let left = existing_lines.get(index).copied().unwrap_or("");
        let right = expected_lines.get(index).copied().unwrap_or("");
        if left != right {
            rows.push(format!(
                "line {}: expected {right:?}, found {left:?}",
                index + 1
            ));
            if rows.len() == 8 {
                rows.push("…".to_owned());
                break;
            }
        }
        index += 1;
    }
    if rows.is_empty() {
        "whitespace or line-ending difference".to_owned()
    } else {
        rows.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::{expected_file, update_requested};

    #[test]
    fn update_env_predicate_matches_the_reference() {
        assert!(!update_requested(None));
        assert!(!update_requested(Some("")));
        assert!(!update_requested(Some("0")));
        assert!(!update_requested(Some("false")));
        assert!(update_requested(Some("1")));
        assert!(update_requested(Some("true")));
        assert!(update_requested(Some("yes")));
    }

    #[test]
    fn expected_file_appends_exactly_one_newline() {
        assert_eq!(expected_file("{\"a\":1}"), "{\"a\":1}\n");
        assert_eq!(expected_file("{\"a\":1}\n"), "{\"a\":1}\n\n");
    }
}
