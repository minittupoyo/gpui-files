//! Settings, bookmarks, and other state shared by both panes.

use std::fs;
use std::path::PathBuf;

use gpui::{App, Global};

use crate::guard;
use crate::keymap::Profile;

/// The folder to open both panes in: `--sandbox <dir>` or a bare `<dir>`.
pub fn start_dir_arg() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next()?;
    let dir = if first == "--sandbox" { args.next()? } else { first };
    Some(PathBuf::from(dir)).filter(|p| p.is_dir())
}

pub fn config_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(base).join("gpui-files").join(name))
}

pub fn read_paths(name: &str) -> Vec<PathBuf> {
    config_file(name)
        .and_then(|f| fs::read_to_string(f).ok())
        .map(|t| t.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect())
        .unwrap_or_default()
}

pub fn write_paths(name: &str, paths: &[PathBuf]) {
    if guard::active() {
        return; // tests must never touch the user's real settings
    }
    if let Some(f) = config_file(name) {
        if let Some(dir) = f.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let text: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let _ = fs::write(f, text.join("\n"));
    }
}

/// Which key bindings to use: `GPUI_FILES_KEYMAP`, else `settings.txt` (ignored in the sandbox
/// so tests are not affected by the user's settings), else Explorer.
pub fn load_profile() -> Profile {
    if let Some(p) = std::env::var("GPUI_FILES_KEYMAP").ok().and_then(|v| Profile::parse(&v)) {
        return p;
    }
    if guard::active() {
        return Profile::Explorer;
    }
    config_file("settings.txt")
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| Profile::from_settings(&t))
        .unwrap_or(Profile::Explorer)
}

/// Pick the colour theme: `GPUI_FILES_THEME`, then `theme = ...` in settings.txt (not in sandbox).
pub fn load_theme() {
    use crate::theme::{Mode, set_mode};
    let from_env = std::env::var("GPUI_FILES_THEME").ok().and_then(|v| Mode::parse(&v));
    let from_file = (!guard::active())
        .then(|| config_file("settings.txt").and_then(|f| fs::read_to_string(f).ok()).and_then(|t| Mode::from_settings(&t)))
        .flatten();
    set_mode(from_env.or(from_file).unwrap_or(Mode::Dark));
}

/// Remember the theme in settings.txt (no-op in sandbox).
pub fn save_theme(mode: crate::theme::Mode) {
    if guard::active() {
        return;
    }
    let Some(f) = config_file("settings.txt") else { return };
    let old = fs::read_to_string(&f).unwrap_or_default();
    if let Some(dir) = f.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(&f, crate::theme::settings_with_theme(&old, mode));
}

/// Bookmarked folders, shared by both panes and persisted on every change.
pub struct Bookmarks(pub Vec<PathBuf>);
impl Global for Bookmarks {}

pub fn save_bookmarks(cx: &App) {
    write_paths("bookmarks.txt", &cx.global::<Bookmarks>().0);
}

/// Files copied or cut with Ctrl+C / Ctrl+X, shared by both panes.
#[derive(Clone, Default)]
pub struct FileClipboard {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}
impl Global for FileClipboard {}

pub fn list_drives() -> Vec<PathBuf> {
    if let Some(root) = guard::root() {
        return vec![root.to_path_buf()];
    }
    if cfg!(windows) {
        ('A'..='Z').map(|c| PathBuf::from(format!("{c}:\\"))).filter(|p| p.exists()).collect()
    } else {
        vec![PathBuf::from("/")]
    }
}
