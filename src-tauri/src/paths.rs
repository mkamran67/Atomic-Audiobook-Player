//! Folder paths are compared by components, never as text (fixes B2: removing
//! `/Books` must not remove books under `/Books2`).

use std::path::{Component, Path, PathBuf};

/// Drops `.` parts, resolves `..` lexically and removes a trailing separator.
/// Does not touch the file system, so it works for folders that are gone.
pub fn normalize(path: &str) -> String {
    let mut out = PathBuf::new();
    for c in Path::new(path).components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

/// True when `path` is `dir` itself or inside it.
pub fn is_within(path: &str, dir: &str) -> bool {
    Path::new(&normalize(path)).starts_with(normalize(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sibling_with_same_prefix_is_not_inside() {
        assert!(!is_within("/Books2/Dune", "/Books"));
    }

    #[test]
    fn child_and_self_are_inside() {
        assert!(is_within("/Books/Dune", "/Books"));
        assert!(is_within("/Books/Dune/Part 1", "/Books/"));
        assert!(is_within("/Books", "/Books"));
    }

    #[test]
    fn normalize_trims_and_resolves() {
        assert_eq!(normalize("/Books/"), "/Books");
        assert_eq!(normalize("/Books/./a/../b"), "/Books/b");
    }
}
