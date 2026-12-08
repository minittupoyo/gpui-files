//! Key bindings, in two profiles.
//!
//! * `Explorer` (default): what Windows Explorer users expect — arrows, Shift/Ctrl selection,
//!   Ctrl+C/X/V, Ctrl+Z, F2, Delete, F5, Alt+←/→/↑, Backspace = back, Ctrl+L, ...
//! * `Vim`: the same, plus the single-letter commands (`j k h l d c x p ...`) of the early versions.
//!   Later bindings win, so the Vim extras override the Explorer ones where they collide.
//!
//! Choose with `GPUI_FILES_KEYMAP=vim|explorer` or a `keymap = vim` line in `settings.txt`.

use gpui::{Global, KeyBinding};

use crate::actions::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Explorer,
    Vim,
}

impl Global for Profile {}

impl Profile {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "explorer" | "windows" | "default" => Some(Self::Explorer),
            "vim" => Some(Self::Vim),
            _ => None,
        }
    }

    /// Parse a settings file: a `keymap = <profile>` line (other lines and comments are ignored).
    pub fn from_settings(text: &str) -> Option<Self> {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == "keymap")
            .and_then(|(_, v)| Self::parse(v))
    }

    /// Hints for the bottom bar.
    pub fn hints(self) -> &'static str {
        match self {
            Self::Explorer => "↑↓ select · Shift range · Ctrl+Space toggle · Enter open · Bksp/Alt+← back · Alt+↑ up · F2 rename · Del trash · Ctrl+C/X/V · Ctrl+Z undo · Ctrl+Shift+N new · Ctrl+F filter · Ctrl+L path · Tab pane · F7/F8 copy/move → · Ctrl+B ★",
            Self::Vim => "j/k move · l open · h up · Space mark · c/x/p · d del · u undo · n new · / filter · s/r sort · . hidden · b ★ · B bookmarks · F5/F6 copy/move → · Tab pane",
        }
    }
}

fn kb<A: gpui::Action>(keys: &str, action: A, ctx: &str) -> KeyBinding {
    KeyBinding::new(keys, action, Some(ctx))
}

pub fn bindings(profile: Profile) -> Vec<KeyBinding> {
    const E: &str = "Explorer";
    let mut b = vec![
        // selection and focus
        kb("down", SelectNext, E),
        kb("up", SelectPrev, E),
        kb("home", SelectFirst, E),
        kb("end", SelectLast, E),
        kb("pagedown", PageDown, E),
        kb("pageup", PageUp, E),
        kb("shift-down", ExtendNext, E),
        kb("shift-up", ExtendPrev, E),
        kb("shift-home", ExtendFirst, E),
        kb("shift-end", ExtendLast, E),
        kb("shift-pagedown", ExtendPageDown, E),
        kb("shift-pageup", ExtendPageUp, E),
        kb("ctrl-down", FocusNext, E),
        kb("ctrl-up", FocusPrev, E),
        kb("space", SelectFocused, E),
        kb("ctrl-space", ToggleFocused, E),
        kb("ctrl-a", SelectAll, E),
        kb("escape", ClearSelection, E),
        // navigation
        kb("enter", OpenSelected, E),
        kb("backspace", GoBack, E),
        kb("alt-left", GoBack, E),
        kb("alt-right", GoForward, E),
        kb("alt-up", GoParent, E),
        kb("f5", Refresh, E),
        kb("ctrl-r", Refresh, E),
        kb("ctrl-l", EditPath, E),
        kb("alt-d", EditPath, E),
        kb("ctrl-f", StartFilter, E),
        kb("f3", StartFilter, E),
        kb("ctrl-e", StartFilter, E),
        kb("tab", SwitchPane, E),
        kb("ctrl-b", ToggleBookmark, E),
        kb("ctrl-shift-b", ShowBookmarks, E),
        kb("ctrl-shift-d", ShowDrives, E),
        kb("ctrl-h", ToggleHidden, E),
        kb("ctrl-shift-e", ToggleTree, E),
        kb("ctrl-shift-t", ToggleTheme, E),
        kb("ctrl-t", NewTab, E),
        kb("ctrl-w", CloseTab, E),
        kb("ctrl-tab", NextTab, E),
        kb("ctrl-shift-tab", PrevTab, E),
        kb("ctrl-shift-f", StartSearch, E),
        kb("ctrl-shift-l", ToggleView, E),
        // file operations
        kb("f2", StartRename, E),
        kb("ctrl-shift-r", StartBulkRename, E),
        kb("ctrl-shift-n", StartNewFolder, E),
        kb("delete", DeleteToTrash, E),
        kb("shift-delete", StartPermanentDelete, E),
        kb("ctrl-c", CopyEntry, E),
        kb("ctrl-x", CutEntry, E),
        kb("ctrl-v", PasteEntry, E),
        kb("ctrl-z", Undo, E),
        kb("f7", CopyToOther, E),
        kb("f8", MoveToOther, E),
        // bookmark / drive picker
        kb("down", PickNext, "Picker"),
        kb("up", PickPrev, "Picker"),
        kb("j", PickNext, "Picker"),
        kb("k", PickPrev, "Picker"),
        kb("enter", PickConfirm, "Picker"),
        kb("escape", PromptCancel, "Picker"),
        kb("delete", PickRemove, "Picker"),
        kb("d", PickRemove, "Picker"),
        kb("ctrl-up", PickMoveUp, "Picker"),
        kb("ctrl-down", PickMoveDown, "Picker"),
        // one-line text prompt
        kb("enter", PromptConfirm, "Prompt"),
        kb("escape", PromptCancel, "Prompt"),
        kb("backspace", PromptBackspace, "Prompt"),
        kb("delete", PromptDelete, "Prompt"),
        kb("left", PromptLeft, "Prompt"),
        kb("right", PromptRight, "Prompt"),
        kb("home", PromptHome, "Prompt"),
        kb("end", PromptEnd, "Prompt"),
        kb("ctrl-v", PromptPaste, "Prompt"),
        // yes/no confirmation
        kb("y", PromptConfirm, "Confirm"),
        kb("enter", PromptConfirm, "Confirm"),
        kb("n", PromptCancel, "Confirm"),
        kb("escape", PromptCancel, "Confirm"),
        kb("escape", PromptCancel, "Menu"),
        // paste conflict: replace / skip / keep both
        kb("r", ConflictReplace, "Conflict"),
        kb("s", ConflictSkip, "Conflict"),
        kb("k", ConflictKeep, "Conflict"),
        kb("enter", ConflictKeep, "Conflict"),
        kb("escape", PromptCancel, "Conflict"),
        kb("n", PromptCancel, "Conflict"),
    ];
    if profile == Profile::Vim {
        b.extend([
            kb("j", SelectNext, E),
            kb("k", SelectPrev, E),
            kb("g", SelectFirst, E),
            kb("shift-g", SelectLast, E),
            kb("l", OpenSelected, E),
            kb("right", OpenSelected, E),
            kb("h", GoParent, E),
            kb("left", GoParent, E),
            kb("backspace", GoParent, E),
            kb("space", ToggleMark, E),
            kb("s", CycleSort, E),
            kb("r", ReverseSort, E),
            kb("/", StartFilter, E),
            kb("n", StartNewFolder, E),
            kb("d", StartDelete, E),
            kb("c", CopyEntry, E),
            kb("x", CutEntry, E),
            kb("p", PasteEntry, E),
            kb("u", Undo, E),
            kb("b", ToggleBookmark, E),
            kb("shift-b", ShowBookmarks, E),
            kb("ctrl-d", ShowDrives, E),
            kb("shift-r", StartBulkRename, E),
            kb(".", ToggleHidden, E),
            kb("f5", CopyToOther, E),
            kb("f6", MoveToOther, E),
        ]);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_parse() {
        assert_eq!(Profile::parse("vim"), Some(Profile::Vim));
        assert_eq!(Profile::parse(" Explorer "), Some(Profile::Explorer));
        assert_eq!(Profile::parse("emacs"), None);
    }

    #[test]
    fn settings_file_is_read() {
        assert_eq!(Profile::from_settings("# comment\nkeymap = vim\n"), Some(Profile::Vim));
        assert_eq!(Profile::from_settings("other = 1"), None);
        assert_eq!(Profile::from_settings("keymap = bogus"), None);
    }

    #[test]
    fn every_binding_string_parses_in_both_profiles() {
        // KeyBinding::new panics on a malformed keystroke, so building the lists is the test.
        assert!(bindings(Profile::Explorer).len() > 60);
        assert!(bindings(Profile::Vim).len() > bindings(Profile::Explorer).len());
    }
}
