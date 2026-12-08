//! Recursive name search below a folder (case-insensitive substring match).

use std::fs;
use std::path::{Path, PathBuf};

use crate::model::is_hidden;

/// Names containing `query`, depth-first, skipping hidden entries and symlinks.
/// Stops after `limit` hits; folders sort before their contents.
pub fn find(root: &Path, query: &str, limit: usize) -> Vec<PathBuf> {
    let needle = query.trim().to_lowercase();
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut subdirs = Vec::new();
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by(|a, b| crate::model::natural_cmp(&a.file_name().to_string_lossy(), &b.file_name().to_string_lossy()));
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() || is_hidden(&name, e.metadata().ok().as_ref()) {
                continue;
            }
            if name.to_lowercase().contains(&needle) {
                out.push(e.path());
                if out.len() >= limit {
                    return out;
                }
            }
            if ft.is_dir() {
                subdirs.push(e.path());
            }
        }
        stack.extend(subdirs.into_iter().rev());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard;

    fn fixture() -> PathBuf {
        let d = guard::test_root().join("search");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("docs/deep")).unwrap();
        fs::create_dir_all(d.join(".hidden")).unwrap();
        fs::write(d.join("Report.txt"), "x").unwrap();
        fs::write(d.join("docs/report-2.md"), "x").unwrap();
        fs::write(d.join("docs/deep/REPORT3"), "x").unwrap();
        fs::write(d.join("docs/deep/other"), "x").unwrap();
        fs::write(d.join(".hidden/report-hidden"), "x").unwrap();
        d
    }

    #[test]
    fn finds_matches_recursively_ignoring_case_and_hidden() {
        let d = fixture();
        let names: Vec<String> =
            find(&d, "report", 100).iter().map(|p| p.strip_prefix(&d).unwrap().display().to_string()).collect();
        assert_eq!(names, [r"Report.txt", r"docs\report-2.md", r"docs\deep\REPORT3"]);
    }

    #[test]
    fn respects_limit_and_empty_query() {
        let d = fixture();
        assert_eq!(find(&d, "report", 2).len(), 2);
        assert!(find(&d, "   ", 10).is_empty());
        assert!(find(&d, "nomatch", 10).is_empty());
    }
}
