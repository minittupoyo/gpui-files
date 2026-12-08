//! Colour themes. The active palette is process-wide so any render code can call `theme()`.

use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// One colour per role (0xRRGGBB).
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg: u32,
    pub panel: u32,
    pub menu: u32,
    pub border: u32,
    pub border_strong: u32,
    pub text: u32,
    pub strong: u32,
    pub dim: u32,
    pub faint: u32,
    pub mute: u32,
    pub disabled: u32,
    pub hover: u32,
    pub hover2: u32,
    pub sel_idle: u32,
    pub sel: u32,
    pub accent_bg: u32,
    pub focus_ring: u32,
    pub dir: u32,
    pub accent: u32,
    pub error: u32,
    pub notice: u32,
    pub filter: u32,
    pub band_fill: u32,
    pub band_edge: u32,
}

pub const DARK: Theme = Theme {
    bg: 0x1e1e1e,
    panel: 0x252526,
    menu: 0x2d2d30,
    border: 0x3c3c3c,
    border_strong: 0x555555,
    text: 0xd4d4d4,
    strong: 0xffffff,
    dim: 0x9a9a9a,
    faint: 0x808080,
    mute: 0x6a6a6a,
    disabled: 0x5a5a5a,
    hover: 0x2a2d2e,
    hover2: 0x3a3d41,
    sel_idle: 0x37373d,
    sel: 0x264f78,
    accent_bg: 0x094771,
    focus_ring: 0x6c6c6c,
    dir: 0x9cdcfe,
    accent: 0x3794ff,
    error: 0xf48771,
    notice: 0x89d185,
    filter: 0xe5c07b,
    band_fill: 0x3794ff33,
    band_edge: 0x3794ffcc,
};

pub const LIGHT: Theme = Theme {
    bg: 0xffffff,
    panel: 0xf3f3f3,
    menu: 0xf8f8f8,
    border: 0xd4d4d4,
    border_strong: 0xb8b8b8,
    text: 0x1f1f1f,
    strong: 0x000000,
    dim: 0x616161,
    faint: 0x6e6e6e,
    mute: 0x8a8a8a,
    disabled: 0xb5b5b5,
    hover: 0xe8e8e8,
    hover2: 0xdcdcdc,
    sel_idle: 0xe4e6f1,
    sel: 0xcce8ff,
    accent_bg: 0xb6d7f2,
    focus_ring: 0x8a8a8a,
    dir: 0x0b5cad,
    accent: 0x0078d4,
    error: 0xc72e0f,
    notice: 0x107c10,
    filter: 0xb36b00,
    band_fill: 0x0078d433,
    band_edge: 0x0078d4cc,
};

static CURRENT: RwLock<Mode> = RwLock::new(Mode::Dark);

pub fn mode() -> Mode {
    *CURRENT.read().unwrap()
}

pub fn set_mode(m: Mode) {
    *CURRENT.write().unwrap() = m;
}

pub fn theme() -> Theme {
    match mode() {
        Mode::Dark => DARK,
        Mode::Light => LIGHT,
    }
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            _ => None,
        }
    }
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
    /// `theme = light` line of a settings file.
    pub fn from_settings(text: &str) -> Option<Self> {
        text.lines().find_map(|l| l.trim().strip_prefix("theme").and_then(|r| r.trim().strip_prefix('=')).and_then(Self::parse))
    }
}

/// `text` with its `theme = ...` line replaced (or added), other lines untouched.
pub fn settings_with_theme(text: &str, mode: Mode) -> String {
    let mut lines: Vec<String> =
        text.lines().filter(|l| !l.trim().starts_with("theme")).map(str::to_string).collect();
    lines.push(format!("theme = {}", mode.name()));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_rewrites_settings() {
        assert_eq!(Mode::from_settings("keymap = vim\ntheme = Light\n"), Some(Mode::Light));
        assert_eq!(Mode::from_settings("keymap = vim\n"), None);
        assert_eq!(Mode::from_settings("theme = blue"), None);
        let out = settings_with_theme("keymap = vim\ntheme = dark\n", Mode::Light);
        assert_eq!(out, "keymap = vim\ntheme = light\n");
        assert_eq!(Mode::from_settings(&out), Some(Mode::Light));
        assert_eq!(settings_with_theme("", Mode::Dark), "theme = dark\n");
    }

    #[test]
    fn toggle_round_trips() {
        assert_eq!(Mode::Dark.toggled().toggled(), Mode::Dark);
        assert_eq!(Mode::parse("DARK"), Some(Mode::Dark));
    }
}
