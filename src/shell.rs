//! The window: bookmark strip, two explorer panes side by side, key-hint bar.

use std::path::PathBuf;

use gpui::{
    App, ClickEvent, Context, Entity, IntoElement, KeyDownEvent, Render, SharedString, Window, div, prelude::*, px, rgb,
};

use crate::actions::*;
use crate::config::{Bookmarks, list_drives, read_paths, save_bookmarks, start_dir_arg, write_paths};
use crate::tree::NavTree;
use crate::explorer::{DragFiles, Explorer};
use crate::guard;
use crate::theme::theme;
use crate::keymap::Profile;

pub struct Shell {
    /// Each tab is a pair of panes; `cur` is the visible one.
    pub tabs: Vec<[Entity<Explorer>; 2]>,
    cur: usize,
    /// False when a start folder was given on the command line.
    persist: bool,
    tree: NavTree,
    tree_open: bool,
    /// Folder the tree last revealed, so collapsing an ancestor by hand sticks.
    revealed: PathBuf,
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
        Self { tabs: vec![panes], cur: 0, persist, tree: NavTree::new(
                // The sandbox root is a canonical `\?\` path; panes use the plain form.
                list_drives().into_iter().map(|p| PathBuf::from(p.to_string_lossy().trim_start_matches(r"\\?\"))).collect(),
            ), tree_open: true, revealed: PathBuf::new() }
    }

    pub fn save_session(&self, cx: &App) {
        if !self.persist {
            return;
        }
        let dirs: Vec<PathBuf> = self.tabs[self.cur].iter().map(|p| p.read(cx).dir.clone()).collect();
        write_paths("session.txt", &dirs);
    }

    fn active(&self, window: &Window, cx: &App) -> usize {
        usize::from(self.tabs[self.cur][1].read(cx).focus_handle.contains_focused(window, cx))
    }

    fn open_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let a = self.active(window, cx);
        let dirs = [0, 1].map(|i| self.tabs[self.cur][i].read(cx).dir.clone());
        let panes = dirs.map(|d| cx.new(|cx| Explorer::with_dir(d, cx)));
        for pane in &panes {
            cx.observe(pane, |_, _, cx| cx.notify()).detach();
        }
        let focus = panes[a].read(cx).focus_handle.clone();
        self.tabs.insert(self.cur + 1, panes);
        self.cur += 1;
        window.focus(&focus);
        cx.notify();
    }
    fn select_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let a = self.active(window, cx);
        self.cur = ix.min(self.tabs.len() - 1);
        window.focus(&self.tabs[self.cur][a].read(cx).focus_handle);
        cx.notify();
    }
    fn on_new_tab(&mut self, _: &NewTab, window: &mut Window, cx: &mut Context<Self>) {
        self.open_tab(window, cx);
    }
    fn on_close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            self.tabs.remove(self.cur);
            self.select_tab(self.cur.saturating_sub(1), window, cx);
        }
    }
    fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab((self.cur + 1) % self.tabs.len(), window, cx);
    }
    fn on_prev_tab(&mut self, _: &PrevTab, window: &mut Window, cx: &mut Context<Self>) {
        self.select_tab((self.cur + self.tabs.len() - 1) % self.tabs.len(), window, cx);
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        let next = crate::theme::mode().toggled();
        crate::theme::set_mode(next);
        crate::config::save_theme(next);
        window.refresh();
        cx.notify();
    }

    fn on_toggle_tree(&mut self, _: &ToggleTree, _: &mut Window, cx: &mut Context<Self>) {
        self.tree_open = !self.tree_open;
        cx.notify();
    }

    fn on_switch(&mut self, _: &SwitchPane, window: &mut Window, cx: &mut Context<Self>) {
        let other = 1 - self.active(window, cx);
        window.focus(&self.tabs[self.cur][other].read(cx).focus_handle);
        cx.notify();
    }

    /// Copy or move the active pane's selection into the other pane's folder (runs as a job there).
    fn transfer_to_other(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let a = self.active(window, cx);
        let paths = self.tabs[self.cur][a].read(cx).targets();
        self.tabs[self.cur][1 - a].update(cx, |e, cx| e.start_transfer(paths, cut, cx));
    }
    fn on_copy_other(&mut self, _: &CopyToOther, w: &mut Window, cx: &mut Context<Self>) {
        self.transfer_to_other(false, w, cx);
    }
    fn on_move_other(&mut self, _: &MoveToOther, w: &mut Window, cx: &mut Context<Self>) {
        self.transfer_to_other(true, w, cx);
    }

    fn on_toggle_bookmark(&mut self, _: &ToggleBookmark, window: &mut Window, cx: &mut Context<Self>) {
        let dir = self.tabs[self.cur][self.active(window, cx)].read(cx).dir.clone();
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
        let pane = self.tabs[self.cur][self.active(window, cx)].clone();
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

impl Shell {
    fn render_tree(&mut self, current: &std::path::Path, active: usize, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut list = div().id("nav-tree").w(px(210.)).flex_none().h_full().overflow_y_scroll().py_1().text_sm();
        for (i, row) in self.tree.rows().into_iter().enumerate() {
            let is_current = row.path == current;
            let (toggle_path, go_path) = (row.path.clone(), row.path.clone());
            list = list.child(
                div()
                    .id(("tree-row", i))
                    .flex()
                    .items_center()
                    .h(px(22.))
                    .pl(px(6. + 14. * row.depth as f32))
                    .pr_2()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .drag_over::<DragFiles>(|s, _, _, _| s.bg(rgb(theme().accent_bg)))
                    .on_drop(cx.listener({
                        let dest = row.path.clone();
                        move |this, f: &DragFiles, window, cx| {
                            let pane = this.tabs[this.cur][active].clone();
                            let copy = window.modifiers().control;
                            pane.update(cx, |p, cx| p.drop_files(&f.paths, dest.clone(), copy, cx));
                        }
                    }))
                    .when(is_current, |d| d.bg(rgb(theme().sel_idle)).text_color(rgb(theme().strong)))
                    .when(!is_current, |d| d.hover(|d| d.bg(rgb(theme().hover))))
                    .child(
                        div()
                            .id(("tree-arrow", i))
                            .w(px(16.))
                            .flex_none()
                            .font_family(crate::model::ICON_FONT)
                            .text_size(px(11.))
                            .text_color(rgb(theme().dim))
                            .cursor_pointer()
                            .child(if row.expanded { "\u{f107}" } else { "\u{f105}" })
                            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                                if ev.standard_click() {
                                    this.tree.toggle(&toggle_path);
                                    cx.notify();
                                }
                                cx.stop_propagation();
                            })),
                    )
                    .child(
                        div()
                            .w(px(20.))
                            .flex_none()
                            .font_family(crate::model::ICON_FONT)
                            .text_color(rgb(0xe8b64a))
                            .child(if row.expanded { "\u{f07c}" } else { "\u{f07b}" }),
                    )
                    .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().child(SharedString::from(row.label)))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if ev.standard_click() {
                            let pane = this.tabs[this.cur][active].clone();
                            window.focus(&pane.read(cx).focus_handle);
                            pane.update(cx, |p, cx| p.navigate(go_path.clone(), None, cx));
                        }
                    })),
            );
        }
        div().id("nav-tree-wrap").flex_none().h_full().border_r_1().border_color(rgb(theme().border)).bg(rgb(theme().panel)).child(list)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active(window, cx);
        let current = self.tabs[self.cur][active].read(cx).dir.clone();
        if self.revealed != current {
            self.tree.reveal(&current);
            self.revealed = current.clone();
        }
        let sidebar = self.tree_open.then(|| self.render_tree(&current, active, cx));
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
        let mut tab_strip = div().flex().h(px(26.)).bg(rgb(theme().panel)).border_b_1().border_color(rgb(theme().border));
        for i in 0..self.tabs.len() {
            let dir = self.tabs[i][0].read(cx).dir.clone();
            let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
            let on = i == self.cur;
            tab_strip = tab_strip.child(
                div()
                    .id(("tab", i))
                    .px_3()
                    .flex()
                    .items_center()
                    .max_w(px(200.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_sm()
                    .cursor_pointer()
                    .border_r_1()
                    .border_color(rgb(theme().border))
                    .when(on, |d| d.bg(rgb(theme().bg)).text_color(rgb(theme().strong)))
                    .when(!on, |d| d.text_color(rgb(theme().dim)).hover(|d| d.bg(rgb(theme().hover))))
                    .child(SharedString::from(name))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        if ev.standard_click() {
                            this.select_tab(i, window, cx);
                        }
                    })),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme().bg))
            .text_color(rgb(theme().text))
            .on_action(cx.listener(Self::on_switch))
            .on_action(cx.listener(Self::on_toggle_tree))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_new_tab))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_prev_tab))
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
                    .bg(if guard::active() { rgb(0xa1260d) } else { rgb(theme().menu) })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(SharedString::from(strip)),
            )
            .when(self.tabs.len() > 1, |d| d.child(tab_strip))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when_some(sidebar, |d, t| d.child(t))
                    .child(div().flex_1().min_w_0().h_full().child(self.tabs[self.cur][0].clone()))
                    .child(div().w(px(1.)).h_full().bg(rgb(theme().border)))
                    .child(div().flex_1().min_w_0().h_full().child(self.tabs[self.cur][1].clone())),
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
