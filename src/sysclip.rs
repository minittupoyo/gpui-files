//! Windows clipboard interop: files copied or cut here can be pasted in Explorer (CF_HDROP plus
//! "Preferred DropEffect"), and files copied in Explorer can be pasted here.
//!
//! Disabled in sandbox mode so tests never touch the user's real clipboard.

use std::path::PathBuf;

use clipboard_win::{Clipboard, raw, register_format};

use crate::guard;

const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

fn effect_format() -> Option<u32> {
    register_format("Preferred DropEffect").map(|f| f.get())
}

/// Put `paths` on the system clipboard as a file list (move if `cut`, else copy).
pub fn write(paths: &[PathBuf], cut: bool) {
    if guard::active() || paths.is_empty() {
        return;
    }
    let strs: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let Ok(_clip) = Clipboard::new_attempts(10) else { return };
    if raw::set_file_list(&strs).is_err() {
        return;
    }
    if let Some(fmt) = effect_format() {
        let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
        let _ = raw::set_without_clear(fmt, &effect.to_le_bytes());
    }
}

/// Empty the system clipboard (after a cut-and-paste has moved the files).
pub fn clear() {
    if guard::active() {
        return;
    }
    if let Ok(_clip) = Clipboard::new_attempts(10) {
        let _ = raw::empty();
    }
}

/// Files on the system clipboard and whether they were cut, if it holds a file list.
pub fn read() -> Option<(Vec<PathBuf>, bool)> {
    if guard::active() {
        return None;
    }
    let _clip = Clipboard::new_attempts(10).ok()?;
    let mut names: Vec<String> = Vec::new();
    raw::get_file_list(&mut names).ok()?;
    if names.is_empty() {
        return None;
    }
    // paths that no longer exist (e.g. after a cut elsewhere) are dropped
    let paths: Vec<PathBuf> = names.into_iter().map(PathBuf::from).filter(|p| p.exists()).collect();
    if paths.is_empty() {
        return None;
    }
    let mut cut = false;
    if let Some(fmt) = effect_format() {
        let mut buf = Vec::new();
        if raw::get_vec(fmt, &mut buf).is_ok() && buf.len() >= 4 {
            let effect = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            cut = effect & DROPEFFECT_MOVE != 0 && effect & DROPEFFECT_COPY == 0;
        }
    }
    Some((paths, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Overwrites the real clipboard, so it only runs on request: `cargo test -- --ignored sysclip`.
    #[test]
    #[ignore]
    fn file_list_round_trips_with_the_drop_effect() {
        let paths = vec![PathBuf::from(r"C:\Windows\notepad.exe"), PathBuf::from(r"C:\Windows\win.ini")];
        write(&paths, true);
        assert_eq!(read(), Some((paths.clone(), true)));
        write(&paths, false);
        assert_eq!(read(), Some((paths, false)));
    }
}
