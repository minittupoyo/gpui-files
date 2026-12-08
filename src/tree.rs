//! Folder tree for the left sidebar: lazily expanded, folders only.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::is_hidden;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: PathBuf,
    pub label: String,
    pub depth: usize,
    pub expanded: bool,
}

#[derive(Debug, Default)]
pub struct NavTree {
    pub roots: Vec<PathBuf>,
    expanded: BTreeSet<PathBuf>,
}

/// Sub-folders of `dir`, sorted by name, hidden ones skipped. Unreadable folders give nothing.
pub fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            // symlinked folders are listed but not followed in the tree (is_dir on file_type is false)
            (e.file_type().ok()?.is_dir() && !is_hidden(&name, Some(&meta))).then(|| (name.to_lowercase(), e.path()))
        })
        .collect();
    v.sort_by(|a, b| crate::model::natural_cmp(&a.0, &b.0));
    v.into_iter().map(|(_, p)| p).collect()
}

fn label_of(p: &Path) -> String {
    match p.file_name() {
        Some(n) => n.to_string_lossy().into_owned(),
        None => p.display().to_string().trim_start_matches(r"\\?\").trim_end_matches('\\').to_string(),
    }
}

impl NavTree {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self { roots, expanded: BTreeSet::new() }
    }

    pub fn toggle(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
    }

    /// Expand every ancestor of `path` that lies under a root, so the current folder is visible.
    pub fn reveal(&mut self, path: &Path) {
        for root in &self.roots {
            if path == root {
                self.expanded.insert(root.clone());
            } else if path.starts_with(root) {
                for a in path.ancestors().skip(1) {
                    self.expanded.insert(a.to_path_buf());
                    if a == root {
                        break;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.expanded.contains(path)
    }

    /// Visible rows, depth-first.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        for r in &self.roots {
            self.push(r, 0, &mut out);
        }
        out
    }

    fn push(&self, p: &Path, depth: usize, out: &mut Vec<Row>) {
        let expanded = self.expanded.contains(p);
        out.push(Row { path: p.to_path_buf(), label: label_of(p), depth, expanded });
        if expanded {
            for c in child_dirs(p) {
                self.push(&c, depth + 1, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard;

    fn fixture(name: &str) -> PathBuf {
        let d = guard::test_root().join(name);
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("b/inner")).unwrap();
        fs::create_dir_all(d.join("A")).unwrap();
        fs::create_dir_all(d.join(".hidden")).unwrap();
        fs::write(d.join("file.txt"), "x").unwrap();
        d
    }

    #[test]
    fn child_dirs_are_sorted_folders_only_without_hidden() {
        let d = fixture("tree-children");
        let names: Vec<_> = child_dirs(&d).iter().map(|p| label_of(p)).collect();
        assert_eq!(names, ["A", "b"]);
    }

    #[test]
    fn rows_follow_expansion() {
        let d = fixture("tree-rows");
        let mut t = NavTree::new(vec![d.clone()]);
        assert_eq!(t.rows().len(), 1);
        t.toggle(&d);
        let labels: Vec<_> = t.rows().iter().map(|r| (r.label.clone(), r.depth)).collect();
        assert_eq!(&labels[1..], [("A".to_string(), 1), ("b".to_string(), 1)]);
        t.toggle(&d.join("b"));
        assert_eq!(t.rows().len(), 4);
        t.toggle(&d);
        assert_eq!(t.rows().len(), 1);
    }

    #[test]
    fn reveal_expands_ancestors_up_to_the_root() {
        let d = fixture("tree-reveal");
        let mut t = NavTree::new(vec![d.clone()]);
        t.reveal(&d.join("b").join("inner"));
        assert!(t.is_expanded(&d) && t.is_expanded(&d.join("b")));
        assert!(!t.is_expanded(&d.join("b").join("inner")));
        assert!(t.rows().iter().any(|r| r.label == "inner"));
        // a path outside every root changes nothing
        let mut t2 = NavTree::new(vec![d.join("A")]);
        t2.reveal(&d.join("b"));
        assert!(!t2.is_expanded(&d));
    }
}
