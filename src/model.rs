//! Plain data for the explorer view: directory entries, sorting, and the one-line prompt.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::SharedString;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: SharedString,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

pub fn is_hidden(name: &str, meta: Option<&fs::Metadata>) -> bool {
    #[cfg(windows)]
    if let Some(m) = meta {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x2 != 0 {
            return true;
        }
    }
    let _ = meta;
    name.starts_with('.')
}

pub fn format_size(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64 / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{v:.1} {}", UNITS[u])
}

pub fn format_time(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()
}

/// Read one folder. Symlinks are followed so links to folders are navigable.
pub fn load_entries(dir: &Path, show_hidden: bool) -> io::Result<Vec<Entry>> {
    Ok(fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let lmeta = e.metadata().ok();
            if !show_hidden && is_hidden(&name, lmeta.as_ref()) {
                return None;
            }
            let meta = fs::metadata(e.path()).ok().or(lmeta);
            let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
            Some(Entry {
                is_dir,
                size: meta.as_ref().filter(|_| !is_dir).map(|m| m.len()),
                modified: meta.as_ref().and_then(|m| m.modified().ok()),
                name: name.into(),
            })
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
}

impl SortKey {
    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Size,
            Self::Size => Self::Modified,
            Self::Modified => Self::Name,
        }
    }
}

/// Folders always come first; the key and direction apply within each group.
pub fn sort_entries(entries: &mut [Entry], key: SortKey, asc: bool) {
    entries.sort_by(|a, b| {
        let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
        let ord = match key {
            SortKey::Name => by_name(),
            SortKey::Size => a.size.cmp(&b.size).then_with(by_name),
            SortKey::Modified => a.modified.cmp(&b.modified).then_with(by_name),
        };
        b.is_dir.cmp(&a.is_dir).then(if asc { ord } else { ord.reverse() })
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Path,
    Filter,
    Rename,
    NewFolder,
    /// `find=>replace` applied to the name of every selected item.
    BulkRename,
    /// Yes/no: move to the recycle bin (`Prompt::text` is a label for the items).
    Delete,
    /// Yes/no: delete for good.
    DeletePermanent,
}

impl PromptKind {
    pub fn is_confirm(self) -> bool {
        matches!(self, Self::Delete | Self::DeletePermanent)
    }
}

#[derive(Debug)]
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
    /// Byte offset into `text`, always on a char boundary.
    pub cursor: usize,
    /// The path being renamed (for `Rename`).
    pub target: Option<PathBuf>,
}

impl Prompt {
    pub fn new(kind: PromptKind, text: String) -> Self {
        let cursor = text.len();
        Self { kind, text, cursor, target: None }
    }
    pub fn insert(&mut self, s: &str) {
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }
    pub fn prev_boundary(&self) -> usize {
        self.text[..self.cursor].char_indices().next_back().map_or(0, |(i, _)| i)
    }
    pub fn next_boundary(&self) -> usize {
        self.text[self.cursor..].chars().next().map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }
    pub fn backspace(&mut self) {
        let start = self.prev_boundary();
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }
    pub fn delete(&mut self) {
        let end = self.next_boundary();
        self.text.replace_range(self.cursor..end, "");
    }
}

/// A list shown in place of the files (bookmarks or drives).
pub struct Picker {
    pub title: &'static str,
    pub items: Vec<PathBuf>,
    pub selected: usize,
    pub is_bookmarks: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool, size: Option<u64>) -> Entry {
        Entry { name: name.to_string().into(), is_dir, size, modified: None }
    }
    fn names(v: &[Entry]) -> Vec<String> {
        v.iter().map(|e| e.name.to_string()).collect()
    }

    #[test]
    fn folders_first_then_name_case_insensitive() {
        let mut v = vec![entry("b.txt", false, Some(1)), entry("Zed", true, None), entry("A.txt", false, Some(2)), entry("alpha", true, None)];
        sort_entries(&mut v, SortKey::Name, true);
        assert_eq!(names(&v), ["alpha", "Zed", "A.txt", "b.txt"]);
        sort_entries(&mut v, SortKey::Name, false); // folders still first
        assert_eq!(names(&v), ["Zed", "alpha", "b.txt", "A.txt"]);
    }

    #[test]
    fn sort_by_size() {
        let mut v = vec![entry("big", false, Some(900)), entry("small", false, Some(1)), entry("dir", true, None)];
        sort_entries(&mut v, SortKey::Size, true);
        assert_eq!(names(&v), ["dir", "small", "big"]);
    }

    #[test]
    fn sizes_are_formatted_in_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn prompt_edits_multibyte_text_on_char_boundaries() {
        let mut p = Prompt::new(PromptKind::Rename, "日本語".into());
        p.cursor = p.prev_boundary(); // before 語
        p.insert("の");
        assert_eq!(p.text, "日本の語");
        p.backspace();
        assert_eq!(p.text, "日本語");
        p.cursor = 0;
        p.delete();
        assert_eq!(p.text, "本語");
        p.cursor = p.text.len();
        p.backspace();
        assert_eq!(p.text, "本");
        p.backspace();
        p.backspace(); // nothing left: must not panic
        assert_eq!(p.text, "");
    }

    #[test]
    fn load_entries_hides_dot_files_unless_asked() {
        let d = crate::guard::test_root().join("model-load");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("a.txt"), "abc").unwrap();
        fs::write(d.join(".hidden"), "").unwrap();
        let shown = load_entries(&d, false).unwrap();
        assert_eq!(shown.len(), 2);
        let all = load_entries(&d, true).unwrap();
        assert_eq!(all.len(), 3);
        let a = all.iter().find(|e| e.name == "a.txt").unwrap();
        assert_eq!((a.is_dir, a.size), (false, Some(3)));
        assert!(all.iter().find(|e| e.name == "sub").unwrap().is_dir);
    }
}
