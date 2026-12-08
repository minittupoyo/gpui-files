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
    Type,
}

impl SortKey {
    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::Size,
            Self::Size => Self::Modified,
            Self::Modified => Self::Type,
            Self::Type => Self::Name,
        }
    }
}

/// Folders always come first; the key and direction apply within each group.
/// Natural, case-insensitive order like Explorer: digit runs compare by value ("p9" < "p10").
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut run = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut n = String::new();
                    while let Some(&c) = it.peek() {
                        if !c.is_ascii_digit() { break; }
                        n.push(c);
                        it.next();
                    }
                    n
                };
                let (m, n) = (run(&mut x), run(&mut y));
                let (m2, n2) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let ord = m2.len().cmp(&n2.len()).then_with(|| m2.cmp(n2));
                if ord != Ordering::Equal { return ord; }
            }
            (Some(c), Some(d)) => {
                let ord = c.to_lowercase().cmp(d.to_lowercase());
                if ord != Ordering::Equal { return ord; }
                x.next();
                y.next();
            }
        }
    }
}

pub fn sort_entries(entries: &mut [Entry], key: SortKey, asc: bool) {
    entries.sort_by(|a, b| {
        let by_name = || natural_cmp(&a.name, &b.name);
        let ord = match key {
            SortKey::Name => by_name(),
            SortKey::Size => a.size.cmp(&b.size).then_with(by_name),
            SortKey::Modified => a.modified.cmp(&b.modified).then_with(by_name),
            SortKey::Type => type_label(a).to_lowercase().cmp(&type_label(b).to_lowercase()).then_with(by_name),
        };
        b.is_dir.cmp(&a.is_dir).then(if asc { ord } else { ord.reverse() })
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Path,
    Filter,
    /// Recursive name search below the current folder.
    Search,
    Rename,
    NewFolder,
    /// `find=>replace` applied to the name of every selected item.
    BulkRename,
    /// Yes/no: move to the recycle bin (`Prompt::text` is a label for the items).
    Delete,
    /// Yes/no: delete for good.
    DeletePermanent,
    /// Paste found items with the same names (`Prompt::text` is a label for them).
    Conflict,
}

impl PromptKind {
    pub fn is_confirm(self) -> bool {
        matches!(self, Self::Delete | Self::DeletePermanent | Self::Conflict)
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
    /// Text being composed by an IME (byte range into `text`).
    pub marked: Option<std::ops::Range<usize>>,
}

impl Prompt {
    pub fn new(kind: PromptKind, text: String) -> Self {
        let cursor = text.len();
        Self { kind, text, cursor, target: None, marked: None }
    }
    /// UTF-16 offset (what the OS input method uses) of a byte offset.
    pub fn utf16_of(&self, byte: usize) -> usize {
        self.text[..byte.min(self.text.len())].encode_utf16().count()
    }
    /// Byte offset of a UTF-16 offset, clamped to the text.
    pub fn byte_of(&self, utf16: usize) -> usize {
        let mut n = 0;
        for (i, c) in self.text.char_indices() {
            if n >= utf16 {
                return i;
            }
            n += c.len_utf16();
        }
        self.text.len()
    }
    fn range_from16(&self, r: Option<std::ops::Range<usize>>) -> std::ops::Range<usize> {
        match r {
            Some(r) => self.byte_of(r.start)..self.byte_of(r.end),
            None => self.marked.clone().unwrap_or(self.cursor..self.cursor),
        }
    }
    /// IME commit: replace `range` (UTF-16; default = composition or cursor) with `new`.
    pub fn ime_replace(&mut self, range: Option<std::ops::Range<usize>>, new: &str) {
        let r = self.range_from16(range);
        self.text.replace_range(r.clone(), new);
        self.cursor = r.start + new.len();
        self.marked = None;
    }
    /// IME composition: replace `range` with `new` and keep it marked; `sel` is the caret inside `new` (UTF-16).
    pub fn ime_mark(&mut self, range: Option<std::ops::Range<usize>>, new: &str, sel: Option<std::ops::Range<usize>>) {
        let r = self.range_from16(range);
        self.text.replace_range(r.clone(), new);
        let end = r.start + new.len();
        self.marked = (!new.is_empty()).then_some(r.start..end);
        self.cursor = match sel {
            Some(s) => {
                let off: usize = new.chars().scan(0, |n, c| { let at = *n; *n += c.len_utf16(); Some((at, c.len_utf8())) })
                    .take_while(|(at, _)| *at < s.end).map(|(_, l)| l).sum();
                (r.start + off).min(end)
            }
            None => end,
        };
    }
    /// Display pieces `(text, composing)` with the caret drawn as "▏".
    pub fn segments(&self) -> Vec<(String, bool)> {
        let mut cuts = vec![0, self.text.len()];
        cuts.push(self.cursor);
        if let Some(m) = &self.marked {
            cuts.extend([m.start, m.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut out = Vec::new();
        for w in cuts.windows(2) {
            if w[0] == self.cursor && w[0] != 0 || w[0] == 0 && self.cursor == 0 {
                out.push(("▏".to_string(), false));
            }
            let composing = self.marked.as_ref().is_some_and(|m| w[0] >= m.start && w[1] <= m.end);
            out.push((self.text[w[0]..w[1]].to_string(), composing));
        }
        if self.cursor == self.text.len() && self.cursor != 0 || self.text.is_empty() {
            out.push(("▏".to_string(), false));
        }
        out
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
    fn natural_name_order() {
        let mut v = ["p10", "p9", "P1", "p12", "p11", "a2", "a02b", "a10"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a2", "a02b", "a10", "P1", "p9", "p10", "p11", "p12"]);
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

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_lowercase())
}

/// Explorer-style type column text: "File folder", "TXT ファイル", "File".
pub fn type_label(e: &Entry) -> String {
    if e.is_dir {
        return "ファイル フォルダー".to_string();
    }
    match extension(&e.name) {
        Some(ext) => format!("{} ファイル", ext.to_uppercase()),
        None => "ファイル".to_string(),
    }
}

/// Family name of the bundled Nerd Fonts symbols font (see `assets/fonts`).
pub const ICON_FONT: &str = "Symbols Nerd Font Mono";

/// Text face used across the UI (bundled, supports Japanese).
pub const TEXT_FONT: &str = "HackGen35 Console NF";

/// Nerd Font glyph and colour for an entry, chosen by extension.
pub fn icon_for(e: &Entry) -> (&'static str, u32) {
    if e.is_dir {
        return ("\u{f07b}", 0xe8b64a); // nf-fa-folder
    }
    match extension(&e.name).as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico") => ("\u{f1c5}", 0x4ec9b0),
        Some("svg") => ("\u{f1c5}", 0xffb13b),
        Some("mp3" | "wav" | "flac" | "ogg" | "m4a") => ("\u{f1c7}", 0xc586c0),
        Some("mp4" | "mkv" | "avi" | "mov" | "webm") => ("\u{f1c8}", 0xc586c0),
        Some("zip" | "7z" | "rar" | "tar" | "gz") => ("\u{f1c6}", 0xdcdcaa),
        Some("pdf") => ("\u{f1c1}", 0xf14c4c),
        Some("doc" | "docx") => ("\u{f1c2}", 0x2b7cd3),
        Some("xls" | "xlsx" | "csv") => ("\u{f1c3}", 0x21a366),
        Some("ppt" | "pptx") => ("\u{f1c4}", 0xd35230),
        Some("exe" | "msi") => ("\u{f013}", 0x9cdcfe),
        Some("bat" | "cmd" | "ps1" | "sh") => ("\u{f120}", 0x89d185),
        Some("rs") => ("\u{e7a8}", 0xdea584),
        Some("py") => ("\u{e73c}", 0x4b8bbe),
        Some("js") => ("\u{e74e}", 0xf0db4f),
        Some("ts") => ("\u{e628}", 0x3178c6),
        Some("html" | "htm") => ("\u{e736}", 0xe44d26),
        Some("css") => ("\u{e749}", 0x42a5f5),
        Some("json" | "toml" | "yml" | "yaml" | "ini") => ("\u{e60b}", 0xcbcb41),
        Some("md" | "markdown") => ("\u{e73e}", 0x9cdcfe),
        Some("c" | "cpp" | "h" | "hpp" | "go" | "java" | "cs" | "lua" | "rb") => ("\u{f1c9}", 0x9cdcfe),
        Some("txt" | "log") => ("\u{f0f6}", 0xd4d4d4),
        _ => ("\u{f016}", 0xd4d4d4),
    }
}

#[cfg(test)]
mod type_tests {
    use super::*;

    fn file(name: &str) -> Entry {
        Entry { name: name.to_string().into(), is_dir: false, size: Some(1), modified: None }
    }

    #[test]
    fn type_labels() {
        assert_eq!(type_label(&file("a.txt")), "TXT ファイル");
        assert_eq!(type_label(&file("Makefile")), "ファイル");
        assert_eq!(type_label(&file(".gitignore")), "ファイル"); // dot-file, no extension
        assert_eq!(type_label(&Entry { is_dir: true, ..file("d") }), "ファイル フォルダー");
    }

    #[test]
    fn icons_by_category() {
        assert_ne!(icon_for(&file("a.png")).0, icon_for(&file("a.txt")).0);
        assert_eq!(icon_for(&file("A.PNG")), icon_for(&file("b.png")));
    }

    #[test]
    fn sort_by_type_groups_extensions() {
        let mut v = vec![file("b.txt"), file("a.zip"), file("c.md")];
        sort_entries(&mut v, SortKey::Type, true);
        let names: Vec<_> = v.iter().map(|e| e.name.to_string()).collect();
        assert_eq!(names, ["c.md", "b.txt", "a.zip"]);
    }
}

#[cfg(test)]
mod ime_tests {
    use super::*;

    #[test]
    fn utf16_offsets_handle_japanese_and_astral_chars() {
        let mut p = Prompt::new(PromptKind::Rename, "aあ😀b".to_string());
        assert_eq!(p.utf16_of(p.text.len()), 1 + 1 + 2 + 1);
        assert_eq!(p.byte_of(2), "aあ".len());
        assert_eq!(p.byte_of(4), "aあ😀".len());
        p.cursor = 0;
        assert_eq!(p.byte_of(99), p.text.len());
    }

    #[test]
    fn composition_then_commit() {
        let mut p = Prompt::new(PromptKind::Rename, "ab".to_string());
        p.cursor = 1; // a|b
        p.ime_mark(None, "に", Some(1..1));
        assert_eq!(p.text, "aにb");
        assert_eq!(p.marked, Some(1..4));
        assert_eq!(p.cursor, 4);
        // the IME refines the same composition
        p.ime_mark(None, "にほん", None);
        assert_eq!(p.text, "aにほんb");
        assert_eq!(p.marked, Some(1..10));
        // commit the converted text over the composition
        p.ime_replace(None, "日本");
        assert_eq!(p.text, "a日本b");
        assert_eq!(p.marked, None);
        assert_eq!(p.cursor, "a日本".len());
    }

    #[test]
    fn explicit_range_replaces_and_empty_mark_clears() {
        let mut p = Prompt::new(PromptKind::Rename, "abc".to_string());
        p.ime_replace(Some(1..2), "XY");
        assert_eq!(p.text, "aXYc");
        p.ime_mark(None, "k", None);
        p.ime_mark(None, "", None);
        assert_eq!(p.marked, None);
    }

    #[test]
    fn segments_show_caret_and_composition() {
        let mut p = Prompt::new(PromptKind::Rename, "ab".to_string());
        p.cursor = 1;
        p.ime_mark(None, "に", None);
        let flat: String = p.segments().iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(flat, "aに▏b");
        assert!(p.segments().iter().any(|(s, c)| s == "に" && *c));
        let empty = Prompt::new(PromptKind::Rename, String::new());
        assert_eq!(empty.segments(), vec![("▏".to_string(), false)]);
    }
}
