//! The window: bookmark strip, two explorer panes side by side, key-hint bar.

use std::path::PathBuf;

use gpui::{App, Context, Entity, IntoElement, KeyDownEvent, Render, SharedString, Window, div, prelude::*, px, rgb};

use crate::actions::*;
use crate::config::{Bookmarks, read_paths, save_bookmarks, start_dir_arg, write_paths};
use crate::explorer::Explorer;
use crate::guard;
use crate::keymap::Profile;

pub struct Shell {
    pub panes: [Entity<Explorer>; 2],
    /// False when a start folder was given on the command line.
    persist: bool,
}

impl Shell {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        // Restore the folders from last time; fall back to the current directory.
        // `gpui-files <dir>` opens both panes there and leaves the saved session alone.
        let arg = start_dir_arg();
        let persist = arg.is_none();
        let saved = match &arg {
            Some(dir) => vec![dir.clone(), dir.clone()],
            None => read_paths("session.txt"),
        };
        let dir = |i: usize| saved.get(i).filter(|p| p.is_dir()).cloned().unwrap_or_else(|| cwd.clone());
        let panes = [dir(0), dir(1)].map(|d| cx.new(|cx| Explorer::with_dir(d, cx)));
        // Re-render the shell when a pane changes (active highlight, bookmark star).
        for pane in &panes {
            cx.observe(pane, |_, _, cx| cx.notify()).detach();
        }
        Self { panes, persist }
    }

    pub fn save_session(&self, cx: &App) {
        if !self.persist {
            return;
        }
        let dirs: Vec<PathBuf> = self.panes.iter().map(|p| p.read(cx).dir.clone()).collect();
        write_paths("session.txt", &dirs);
    }

    fn active(&self, window: &Window, cx: &App) -> usize {
        usize::from(self.panes[1].read(cx).focus_handle.contains_focused(window, cx))
    }

    fn on_switch(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        let other = 1 - self.active(window, cx);
        window.focus(&self.panes[other].read(cx).focus_handle);
        cx.notify();
    }

    /// Copy or move the active pane's selection into the other pane's folder (runs as a job there).
    fn transfer_to_other(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let a = self.active(window, cx);
        let paths = self.panes[a].read(cx).targets();
        self.panes[1 - a].update(cx, |e, cx| e.start_transfer(paths, cut, cx));
    }
    fn on_copy_other(&mut self, _: &CopyToOther, w: &mut Window, cx: &mut Context<Self>) {
        self.transfer_to_other(false, w, cx);
    }
    fn on_move_other(&mut self, _: &MoveToOther, w: &mut Window, cx: &mut Context<Self>) {
        self.transfer_to_other(true, w, cx);
    }

    fn on_toggle_bookmark(&mut self, _: &ToggleBookmark, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.panes[self.active(window, cx)].read(cx).dir.clone();
        let list = &mut cx.global_mut::<Bookmarks>().0;
        match list.iter().position(|b| *b == dir) {
            Some(ix) => {
                list.remove(ix);
            }
            None => list.push(dir),
        }
        save_bookmarks(cx);
        cx.notify();
    }

    /// Digits 1-9 jump to a bookmark (Alt+digit in the Explorer profile, plain digit in Vim);
    /// ignored while the pane is in a prompt.
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let wanted_alt = *cx.global::<Profile>() == Profile::Explorer;
        if k.modifiers.control || k.modifiers.platform || k.modifiers.alt != wanted_alt {
            return;
        }
        let pane = self.panes[self.active(window, cx)].clone();
        if pane.read(cx).prompt.is_some() || pane.read(cx).picker.is_some() {
            return;
        }
        let Some(ix) = k.key.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) else { return };
        if let Some(path) = cx.global::<Bookmarks>().0.get(ix - 1).cloned() {
            pane.update(cx, |e, cx| {
                if path.is_dir() {
                    e.navigate(path, None, cx);
                } else {
                    e.error = Some(format!("{}: no longer exists", path.display()).into());
                    cx.notify();
                }
            });
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active(window, cx);
        let current = self.panes[active].read(cx).dir.clone();
        let bookmarks = cx.global::<Bookmarks>().0.clone();
        let profile = *cx.global::<Profile>();
        let strip = if let Some(root) = guard::root() {
            format!("SANDBOX — changes are confined to {}", root.display().to_string().trim_start_matches(r"\\?\"))
        } else if bookmarks.is_empty() {
            "★ bookmark this folder with Ctrl+B".to_string()
        } else {
            let items: Vec<String> = bookmarks
                .iter()
                .take(9)
                .enumerate()
                .map(|(i, p)| {
                    let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
                    format!("{} {name}", i + 1)
                })
                .collect();
            format!("{} {}", if bookmarks.contains(&current) { "★" } else { "☆" }, items.join("   "))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x1e1e1e))
            .text_color(rgb(0xd4d4d4))
            .on_action(cx.listener(Self::on_switch))
            .on_action(cx.listener(Self::on_copy_other))
            .on_action(cx.listener(Self::on_move_other))
            .on_action(cx.listener(Self::on_toggle_bookmark))
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .px_3()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .text_sm()
                    .text_color(if guard::active() { rgb(0xffffff) } else { rgb(0xcca700) })
                    .bg(if guard::active() { rgb(0xa1260d) } else { rgb(0x2d2d30) })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(strip)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().h_full().child(self.panes[0].clone()))
                    .child(div().w(px(1.)).h_full().bg(rgb(0x3c3c3c)))
                    .child(div().flex_1().min_w_0().h_full().child(self.panes[1].clone())),
            )
            .child(
                div()
                    .px_3()
                    .py_1()
                    .bg(rgb(0x007acc))
                    .text_sm()
                    .text_color(rgb(0xffffff))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(profile.hints()),
            )
    }
}
