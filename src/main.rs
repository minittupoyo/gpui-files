#![cfg_attr(windows, windows_subsystem = "windows")]

mod actions;
mod config;
mod crumbs;
mod explorer;
mod guard;
mod history;
mod keymap;
mod model;
mod ops;
mod selection;
mod search;
mod shell;
mod sysclip;
mod theme;
mod tree;
mod typeahead;

use std::path::PathBuf;

use gpui::{App, AppContext, Application, Bounds, Focusable, WindowBounds, WindowOptions, px, size};

use crate::config::{Bookmarks, FileClipboard, load_profile, read_paths};
use crate::ops::UndoStack;
use crate::shell::Shell;

fn main() {
    // `gpui-files --sandbox <dir>`: confine everything to <dir> (used by the UI tests).
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--sandbox") {
        let Some(dir) = args.next() else {
            eprintln!("--sandbox needs a folder");
            std::process::exit(2);
        };
        if let Err(e) = guard::enable(std::path::Path::new(&dir)) {
            eprintln!("--sandbox {}: {e}", PathBuf::from(dir).display());
            std::process::exit(2);
        }
    }
    Application::new().run(|cx: &mut App| {
        let bookmarks = if guard::active() { Vec::new() } else { read_paths("bookmarks.txt") };
        cx.set_global(Bookmarks(bookmarks));
        cx.set_global(UndoStack::default());
        cx.set_global(FileClipboard::default());
        // Bundled Nerd Fonts symbols (MIT), used for file icons.
        let _ = cx.text_system().add_fonts(vec![
            std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/SymbolsNerdFontMono-Regular.ttf").as_slice()),
            // HackGen35 Console NF (OFL): Japanese + Nerd Font text face for the whole UI.
            std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/HackGen35ConsoleNF-Regular.ttf").as_slice()),
        ]);
        crate::config::load_theme();
        let profile = load_profile();
        cx.set_global(profile);
        cx.bind_keys(keymap::bindings(profile));

        let bounds = Bounds::centered(None, size(px(1100.), px(620.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions { title: Some("gpui-files".into()), ..Default::default() }),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(Shell::new);
                let closing = view.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    closing.read(cx).save_session(cx);
                    true
                });
                window.focus(&view.read(cx).tabs[0].read(cx).focus_handle(cx));
                view
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
