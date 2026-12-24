//! Names of files that work on every system.

use std::path::{Path, PathBuf};

/// Turns a name that somebody has chosen into the name of a file or folder.
pub fn file_name(name: &str) -> String {
    let is_bad = |c: char| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*');
    let name: String = name.chars().map(|c| if is_bad(c) { '-' } else { c }).collect();
    let name = name.trim_start_matches([' ', '-']).trim_end_matches([' ', '.']);
    let mut end = name.len().min(200);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].into()
}

/// Why a name cannot be the name of a file, if so.
pub fn trouble(name: &str) -> Option<&'static str> {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
        "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    if name.trim().is_empty() {
        Some("Enter a name")
    } else if name != file_name(name) {
        Some("File names cannot contain < > : \" / \\ | ? * or end with a dot or a space")
    } else if RESERVED.contains(&stem.as_str()) {
        Some("Windows reserves this name")
    } else {
        None
    }
}

/// A path in a folder that is still free, with a number if it has to be.
pub fn free_path(folder: &Path, name: &str, extension: Option<&str>) -> PathBuf {
    let path = |name: String| match extension {
        Some(extension) => folder.join(format!("{name}.{extension}")),
        None => folder.join(name),
    };
    let numbered = (2..).map(|n| path(format!("{name} {n}")));
    std::iter::once(path(name.into())).chain(numbered).find(|path| !path.exists()).expect("there is always a next one")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_file_names() {
        assert_eq!(file_name(" GET /users?id=1 "), "GET -users-id=1");
        assert_eq!(file_name("--a.b.. "), "a.b");
        assert_eq!(file_name(&"é".repeat(150)).len(), 200);
        assert_eq!(trouble("users"), None);
        for bad in ["", "  ", "a/b", "a.", "nul", "Com1.txt"] {
            assert!(trouble(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(free_path(folder.path(), "a", Some("bru")), folder.path().join("a.bru"));
        std::fs::write(folder.path().join("a.bru"), "").unwrap();
        assert_eq!(free_path(folder.path(), "a", Some("bru")), folder.path().join("a 2.bru"));
        std::fs::create_dir(folder.path().join("b")).unwrap();
        assert_eq!(free_path(folder.path(), "b", None), folder.path().join("b 2"));
    }
}
