//! One file-list pane: Windows-Explorer-style selection, history, background jobs, live refresh.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{
    Action, App, Bounds, ClickEvent, ElementInputHandler, EntityInputHandler, UTF16Selection, canvas, Context, ExternalPaths, FocusHandle, Focusable, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, NavigationDirection, MouseUpEvent, Pixels, Point, Render, ScrollStrategy, SharedString,
    Task, UniformListScrollHandle, Window, anchored, deferred, div, prelude::*, px, relative, rgb, rgba, uniform_list,
};
use notify::{RecursiveMode, Watcher};

use crate::actions::*;
use crate::config::{Bookmarks, FileClipboard, list_drives, save_bookmarks};
use crate::guard;
use crate::theme::theme;
use crate::history::NavHistory;
use crate::keymap::Profile;
use crate::model::{self, Entry, Picker, Prompt, PromptKind, SortKey, format_size, format_time};
use crate::ops::{self, Job, JobKind, UndoBatch, UndoOp, UndoStack};
use crate::selection::{MoveMode, Selection};
use crate::typeahead::TypeAhead;

const ROW_HEIGHT: f32 = 28.0;
const SEARCH_LIMIT: usize = 2000;
const ICON_W: f32 = 22.0;
const SIZE_W: f32 = 76.0;
const TYPE_W: f32 = 112.0;
const DATE_W: f32 = 158.0;

/// Resizable detail columns (their handles sit on the left edge of the column).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Col {
    Size,
    Type,
    Date,
}

/// Files being dragged out of a list row (dropped on folders, panes or tree nodes).
pub struct DragFiles {
    pub paths: Vec<PathBuf>,
}

/// What follows the pointer during a drag.
struct DragLabel(String);
impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(theme().accent_bg))
            .border_1()
            .border_color(rgb(theme().accent))
            .text_color(rgb(theme().strong))
            .text_sm()
            .child(SharedString::from(self.0.clone()))
    }
}

/// One entry of the right-click menu.
struct MenuItem {
    label: &'static str,
    hint: &'static str,
    action: Box<dyn Action>,
}

/// The right-click menu, anchored at a window position.
struct Menu {
    pos: Point<Pixels>,
    items: Vec<MenuItem>,
}

/// A rubber-band selection in progress (mouse pressed in the list).
struct Drag {
    /// Press position in window coordinates.
    start_win: Point<Pixels>,
    /// Press position relative to the top of the (scrolled) list content.
    start_content_y: Pixels,
    cur_win: Point<Pixels>,
    /// Rows that were selected before the drag (kept when Ctrl is held).
    base: Vec<usize>,
    /// True once the pointer moved far enough to count as a drag rather than a click.
    active: bool,
}

pub struct Explorer {
    pub dir: PathBuf,
    /// Everything in `dir` (sorted); `entries` is the filtered view that is displayed.
    all: Vec<Entry>,
    pub entries: Vec<Entry>,
    pub filter: String,
    pub sel: Selection,
    show_hidden: bool,
    /// Transfer waiting for the user's answer to a name conflict.
    pending: Option<(Vec<PathBuf>, bool, PathBuf)>,
    /// Result slot of a search running on a worker thread.
    search: Option<std::sync::Arc<std::sync::Mutex<Option<Vec<PathBuf>>>>>,
    menu: Option<Menu>,
    /// Column widths: size, type, date.
    col_w: [f32; 3],
    /// List view: names only, no detail columns.
    compact: bool,
    col_drag: Option<(Col, Pixels, f32)>,
    /// Left button held in the list (rubber band or file drag): drives edge auto-scroll.
    pressing: bool,
    /// The press landed on a row's icon/name (a file drag), not on blank space.
    name_press: bool,
    auto: Option<Task<()>>,
    sort_key: SortKey,
    sort_asc: bool,
    pub prompt: Option<Prompt>,
    pub picker: Option<Picker>,
    pub error: Option<SharedString>,
    pub notice: Option<SharedString>,
    pub focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    history: NavHistory,
    typeahead: TypeAhead,
    drag: Option<Drag>,
    /// Set when a drag finished so the click that follows it doesn't reset the selection.
    suppress_click: bool,
    job: Option<Job>,
    watcher: Option<notify::RecommendedWatcher>,
    /// Set by the watcher thread when something changed in `dir`.
    dirty: Arc<AtomicBool>,
    _tick: Task<()>,
}

impl Explorer {
    pub fn with_dir(dir: PathBuf, cx: &mut Context<Self>) -> Self {
        // Polls the folder watcher and the running job a few times a second.
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                if this.update(cx, |t, cx| t.tick(cx)).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            dir,
            all: Vec::new(),
            entries: Vec::new(),
            filter: String::new(),
            sel: Selection::default(),
            show_hidden: false,
            pending: None,
            search: None,
            menu: None,
            col_w: [SIZE_W, TYPE_W, DATE_W],
            compact: false,
            col_drag: None,
            pressing: false,
            name_press: false,
            auto: None,
            sort_key: SortKey::Name,
            sort_asc: true,
            prompt: None,
            picker: None,
            error: None,
            notice: None,
            focus_handle: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            history: NavHistory::default(),
            typeahead: TypeAhead::default(),
            drag: None,
            suppress_click: false,
            job: None,
            watcher: None,
            dirty: Arc::new(AtomicBool::new(false)),
            _tick: tick,
        };
        match model::load_entries(&this.dir, false) {
            Ok(entries) => this.all = entries,
            Err(e) => this.error = Some(format!("{}: {e}", this.dir.display()).into()),
        }
        this.rebuild_view();
        this.rewatch();
        this
    }

    // ---- listing ------------------------------------------------------------------------

    fn selected_names(&self) -> (HashSet<SharedString>, Option<SharedString>) {
        let names = self.sel.indices().filter_map(|i| self.entries.get(i)).map(|e| e.name.clone()).collect();
        (names, self.entries.get(self.sel.focus()).map(|e| e.name.clone()))
    }

    /// Re-sort and re-filter `all` into `entries`, keeping the selection on the same *names*.
    fn rebuild_view(&mut self) {
        let (names, focus) = self.selected_names();
        let old_focus = self.sel.focus();
        model::sort_entries(&mut self.all, self.sort_key, self.sort_asc);
        let needle = self.filter.to_lowercase();
        self.entries = self
            .all
            .iter()
            .filter(|e| needle.is_empty() || e.name.to_lowercase().contains(&needle))
            .cloned()
            .collect();
        let selected: Vec<usize> =
            self.entries.iter().enumerate().filter(|(_, e)| names.contains(&e.name)).map(|(i, _)| i).collect();
        let focus_ix = focus.and_then(|f| self.entries.iter().position(|e| e.name == f)).unwrap_or(old_focus);
        self.sel.restore(selected, focus_ix, self.entries.len());
    }

    /// Re-read the folder from disk (selection is kept by name). If the folder itself vanished,
    /// fall back to the nearest parent that still exists.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        match model::load_entries(&self.dir, self.show_hidden) {
            Ok(entries) => {
                self.all = entries;
                self.rebuild_view();
            }
            Err(_) => {
                let parent = self.dir.ancestors().skip(1).find(|p| p.is_dir()).map(Path::to_path_buf);
                if let Some(parent) = parent {
                    self.go_to(parent, None, false, cx);
                }
            }
        }
        cx.notify();
    }

    fn rewatch(&mut self) {
        self.watcher = None;
        let dirty = self.dirty.clone();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                dirty.store(true, Ordering::Relaxed);
            }
        })
        .ok();
        if let Some(w) = watcher.as_mut() {
            let _ = w.watch(&self.dir, RecursiveMode::NonRecursive);
        }
        self.watcher = watcher;
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.job.as_ref().is_some_and(Job::is_finished) {
            self.finish_job(cx);
        } else if self.job.is_some() {
            cx.notify(); // progress bar
        }
        let done = self.search.as_ref().and_then(|slot| slot.lock().unwrap().take());
        if let Some(hits) = done {
            self.search = None;
            let n = hits.len();
            if n == 0 {
                self.notice = Some("search: no matches".into());
            } else {
                self.notice = Some(format!("search: {n} match(es){}", if n >= SEARCH_LIMIT { " (limit reached)" } else { "" }).into());
                self.picker = Some(Picker { title: "search results", items: hits, selected: 0, is_bookmarks: false });
            }
            cx.notify();
        }
        if self.dirty.swap(false, Ordering::Relaxed) {
            self.refresh(cx);
        }
    }

    // ---- navigation ----------------------------------------------------------------------

    /// Show `new_dir`. On success the filter and selection are reset; `record` adds the old folder
    /// to the back list. Returns false (and shows the error) if the folder can't be read.
    fn go_to(&mut self, new_dir: PathBuf, select_name: Option<&str>, record: bool, cx: &mut Context<Self>) -> bool {
        if let Err(e) = guard::check(&new_dir) {
            self.error = Some(e.to_string().into());
            cx.notify();
            return false;
        }
        match model::load_entries(&new_dir, self.show_hidden) {
            Err(e) => {
                self.error = Some(format!("{}: {e}", new_dir.display()).into());
                cx.notify();
                false
            }
            Ok(entries) => {
                if record {
                    self.history.visit(self.dir.clone());
                }
                self.dir = new_dir;
                self.filter.clear();
                self.all = entries;
                self.entries.clear();
                self.sel = Selection::default();
                self.rebuild_view();
                self.error = None;
                self.notice = None;
                self.picker = None;
                match select_name.and_then(|n| self.entries.iter().position(|e| e.name.as_ref() == n)) {
                    Some(ix) => {
                        self.sel.select_only(ix);
                        self.scroll_into_view();
                    }
                    None => self.scroll.scroll_to_item(0, ScrollStrategy::Top),
                }
                self.rewatch();
                cx.notify();
                true
            }
        }
    }

    pub fn navigate(&mut self, new_dir: PathBuf, select_name: Option<&str>, cx: &mut Context<Self>) {
        self.go_to(new_dir, select_name, true, cx);
    }

    fn on_go_parent(&mut self, _: &GoParent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent() {
            let name = self.dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.navigate(parent.to_path_buf(), name.as_deref(), cx);
        }
    }
    fn on_go_back(&mut self, _: &GoBack, _: &mut Window, cx: &mut Context<Self>) {
        self.go_back(cx);
    }
    fn on_go_forward(&mut self, _: &GoForward, _: &mut Window, cx: &mut Context<Self>) {
        self.go_forward(cx);
    }
    fn go_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.dir.parent() {
            let name = self.dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.navigate(parent.to_path_buf(), name.as_deref(), cx);
        }
    }
    fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.history.back(self.dir.clone()) {
            if !self.go_to(target.clone(), None, false, cx) {
                self.history.undo_back(target);
            }
        }
    }
    fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.history.forward(self.dir.clone()) {
            if !self.go_to(target.clone(), None, false, cx) {
                self.history.undo_forward(target);
            }
        }
    }
    fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let items: Vec<Entry> = self.sel.indices().filter_map(|i| self.entries.get(i).cloned()).collect();
        match items.as_slice() {
            [] => {}
            [one] if one.is_dir => self.navigate(self.dir.join(one.name.as_ref()), None, cx),
            many => {
                for e in many.iter().filter(|e| !e.is_dir) {
                    let path = self.dir.join(e.name.as_ref());
                    if let Err(err) = guard::open(&path) {
                        self.error = Some(format!("{}: {err}", path.display()).into());
                        break;
                    }
                }
                cx.notify();
            }
        }
    }
    fn on_open(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        self.open_selected(cx);
    }

    // ---- selection -----------------------------------------------------------------------

    fn page_rows(&self) -> isize {
        let viewport = self.scroll.0.borrow().base_handle.bounds().size.height;
        ((viewport / px(ROW_HEIGHT)) as isize - 1).max(1)
    }

    fn step(&mut self, delta: isize, mode: MoveMode, cx: &mut Context<Self>) {
        self.sel.step(delta, mode, self.entries.len());
        self.scroll_into_view();
        cx.notify();
    }
    fn jump(&mut self, target: usize, mode: MoveMode, cx: &mut Context<Self>) {
        self.sel.jump(target, mode, self.entries.len());
        self.scroll_into_view();
        cx.notify();
    }

    fn on_select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, MoveMode::Replace, cx);
    }
    fn on_select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, MoveMode::Replace, cx);
    }
    fn on_select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(0, MoveMode::Replace, cx);
    }
    fn on_select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(usize::MAX, MoveMode::Replace, cx);
    }
    fn on_page_down(&mut self, _: &PageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(self.page_rows(), MoveMode::Replace, cx);
    }
    fn on_page_up(&mut self, _: &PageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-self.page_rows(), MoveMode::Replace, cx);
    }
    fn on_extend_next(&mut self, _: &ExtendNext, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, MoveMode::Extend, cx);
    }
    fn on_extend_prev(&mut self, _: &ExtendPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, MoveMode::Extend, cx);
    }
    fn on_extend_first(&mut self, _: &ExtendFirst, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(0, MoveMode::Extend, cx);
    }
    fn on_extend_last(&mut self, _: &ExtendLast, _: &mut Window, cx: &mut Context<Self>) {
        self.jump(usize::MAX, MoveMode::Extend, cx);
    }
    fn on_extend_page_down(&mut self, _: &ExtendPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(self.page_rows(), MoveMode::Extend, cx);
    }
    fn on_extend_page_up(&mut self, _: &ExtendPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-self.page_rows(), MoveMode::Extend, cx);
    }
    fn on_focus_next(&mut self, _: &FocusNext, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, MoveMode::FocusOnly, cx);
    }
    fn on_focus_prev(&mut self, _: &FocusPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, MoveMode::FocusOnly, cx);
    }
    /// Space: select the focused row if it isn't selected yet.
    fn on_select_focused(&mut self, _: &SelectFocused, _: &mut Window, cx: &mut Context<Self>) {
        if self.typeahead.active(Instant::now()) {
            self.type_ahead(" ", cx); // a space inside a name being typed
            return;
        }
        if !self.entries.is_empty() && !self.sel.contains(self.sel.focus()) {
            self.sel.toggle(self.sel.focus());
            cx.notify();
        }
    }
    fn on_toggle_focused(&mut self, _: &ToggleFocused, _: &mut Window, cx: &mut Context<Self>) {
        if !self.entries.is_empty() {
            self.sel.toggle(self.sel.focus());
            cx.notify();
        }
    }
    /// Vim-style mark: toggle the focused row and move down without touching other rows.
    fn on_toggle_mark(&mut self, _: &ToggleMark, _: &mut Window, cx: &mut Context<Self>) {
        if !self.entries.is_empty() {
            self.sel.toggle(self.sel.focus());
            self.step(1, MoveMode::FocusOnly, cx);
        }
    }
    fn on_select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.sel.select_all(self.entries.len());
        cx.notify();
    }
    /// Esc: cancel a running job, otherwise clear the filter and the selection.
    fn on_clear_selection(&mut self, _: &ClearSelection, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(job) = self.job.as_ref().filter(|j| !j.is_finished()) {
            job.cancel();
            self.notice = Some("cancelling…".into());
        } else {
            self.filter.clear();
            self.rebuild_view();
            self.sel.clear();
            self.typeahead.clear();
        }
        cx.notify();
    }

    /// Click: plain = select, Ctrl = toggle, Shift = range, Ctrl+Shift = add range. Double-click opens.
    fn on_row_click(&mut self, ix: usize, ev: &ClickEvent, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.suppress_click) || !ev.standard_click() || ix >= self.entries.len() {
            return;
        }
        let m = ev.modifiers();
        if ev.click_count() >= 2 && !m.control && !m.shift {
            self.sel.select_only(ix);
            self.open_selected(cx);
            return;
        }
        match (m.control, m.shift) {
            (true, true) => self.sel.add_range_to(ix),
            (true, false) => self.sel.toggle(ix),
            (false, true) => self.sel.extend_to(ix),
            (false, false) => self.sel.select_only(ix),
        }
        self.scroll_into_view();
        cx.notify();
    }

    /// Type-ahead: jump to the next name starting with what was typed.
    fn type_ahead(&mut self, text: &str, cx: &mut Context<Self>) {
        self.typeahead.push(text, Instant::now());
        let hit = {
            let names: Vec<&str> = self.entries.iter().map(|e| e.name.as_ref()).collect();
            self.typeahead.find(&names, self.sel.focus(), self.sel.contains(self.sel.focus()))
        };
        if let Some(ix) = hit {
            self.sel.select_only(ix);
            self.scroll_into_view();
            cx.notify();
        }
    }

    /// Row under a window-space y coordinate (may be past the last row).
    fn row_at(&self, y: Pixels) -> isize {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let content_y = y - handle.bounds().origin.y - handle.offset().y;
        (content_y / px(ROW_HEIGHT)).floor() as isize
    }

    fn on_context_menu(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        if self.prompt.is_some() || self.picker.is_some() {
            return;
        }
        let row = self.row_at(ev.position.y);
        let item = |label, hint, action: Box<dyn Action>| MenuItem { label, hint, action };
        let on_row = row >= 0 && (row as usize) < self.entries.len();
        if on_row {
            if !self.sel.contains(row as usize) {
                self.sel.select_only(row as usize);
            }
        } else {
            self.sel.clear();
        }
        let items = if on_row {
            vec![
                item("Open", "Enter", Box::new(OpenSelected)),
                item("Cut", "Ctrl+X", Box::new(CutEntry)),
                item("Copy", "Ctrl+C", Box::new(CopyEntry)),
                item("Paste", "Ctrl+V", Box::new(PasteEntry)),
                item("Rename", "F2", Box::new(StartRename)),
                item("Delete", "Del", Box::new(DeleteToTrash)),
            ]
        } else {
            vec![
                item("New folder", "Ctrl+Shift+N", Box::new(StartNewFolder)),
                item("Paste", "Ctrl+V", Box::new(PasteEntry)),
                item("Refresh", "F5", Box::new(Refresh)),
            ]
        };
        self.menu = Some(Menu { pos: ev.position, items });
        cx.notify();
    }

    /// Files dropped on `dest`: move them (Ctrl = copy), ignoring no-ops and drops into themselves.
    pub fn drop_files(&mut self, paths: &[PathBuf], dest: PathBuf, copy: bool, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths
            .iter()
            .filter(|p| p.parent() != Some(dest.as_path()) || copy)
            .filter(|p| !dest.starts_with(p))
            .cloned()
            .collect();
        self.start_transfer_into(paths, dest, !copy, cx);
    }

    fn on_list_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle);
        self.suppress_click = false;
        self.pressing = true;
        self.ensure_autoscroll(window, cx);
        // A press on a row's icon/name may become a file drag; blank space (including the empty
        // part of a row) starts a rubber band.
        if std::mem::take(&mut self.name_press) {
            return;
        }
        let handle = self.scroll.0.borrow().base_handle.clone();
        let content_y = ev.position.y - handle.bounds().origin.y - handle.offset().y;
        let base = if ev.modifiers.control { self.sel.indices().collect() } else { Vec::new() };
        self.drag = Some(Drag {
            start_win: ev.position,
            start_content_y: content_y,
            cur_win: ev.position,
            base,
            active: false,
        });
        cx.notify();
    }

    /// Dragging from blank space selects every row between the press point and the pointer.
    fn on_list_mouse_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let cur_row = self.row_at(ev.position.y);
        let Some(drag) = self.drag.as_mut() else { return };
        drag.cur_win = ev.position;
        if !drag.active {
            let moved = (ev.position.x - drag.start_win.x).abs().max((ev.position.y - drag.start_win.y).abs());
            if moved < px(4.) {
                return;
            }
            drag.active = true;
        }
        self.suppress_click = true;
        self.band_select(cur_row);
        cx.notify();
    }

    /// Select the rows between where the rubber band started and `cur_row`.
    fn band_select(&mut self, cur_row: isize) {
        let Some(drag) = self.drag.as_ref().filter(|d| d.active) else { return };
        let (start_content, base) = (drag.start_content_y, drag.base.clone());
        let (a, b) = ((start_content / px(ROW_HEIGHT)).floor() as isize, cur_row);
        let len = self.entries.len() as isize;
        let (lo, hi) = (a.min(b).max(0), a.max(b).min(len - 1));
        let mut rows: Vec<usize> = if lo <= hi { (lo as usize..=hi as usize).collect() } else { Vec::new() };
        rows.extend(base);
        let focus = b.clamp(0, (len - 1).max(0)) as usize;
        self.sel.restore(rows, focus, self.entries.len());
    }

    /// While the button is held, scroll the list when the pointer is near (or past) its top or
    /// bottom edge — for rubber-band selection and for file drags.
    fn ensure_autoscroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.auto.is_some() {
            return;
        }
        self.auto = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let keep = this.update_in(cx, |this, window, cx| this.autoscroll_step(window, cx)).unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    fn autoscroll_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.pressing {
            self.auto = None;
            return false;
        }
        let band = self.drag.as_ref().is_some_and(|d| d.active);
        if !band && !cx.has_active_drag() {
            return true; // a plain press: nothing to scroll for (yet)
        }
        let handle = self.scroll.0.borrow().base_handle.clone();
        let bounds = handle.bounds();
        let y = window.mouse_position().y;
        const EDGE: f32 = 36.0;
        let (top, bottom) = (bounds.origin.y, bounds.origin.y + bounds.size.height);
        let dy = if y < top + px(EDGE) {
            // pointer in (or above) the top zone: scroll up, faster the further it is
            f32::from(top + px(EDGE) - y)
        } else if y > bottom - px(EDGE) {
            -f32::from(y - (bottom - px(EDGE)))
        } else {
            0.0
        };
        let step = (dy * 0.35).clamp(-28.0, 28.0);
        if step.abs() < 0.5 {
            return true;
        }
        let max_off = (self.entries.len() as f32 * ROW_HEIGHT - f32::from(bounds.size.height)).max(0.0);
        let mut off = handle.offset();
        let new_y = (f32::from(off.y) + step).clamp(-max_off, 0.0);
        if (new_y - f32::from(off.y)).abs() < 0.01 {
            return true;
        }
        off.y = px(new_y);
        handle.set_offset(off);
        if band {
            let row = self.row_at(y);
            self.band_select(row);
        }
        cx.notify();
        true
    }

    fn on_list_mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pressing = false;
        let Some(drag) = self.drag.take() else { return };
        if !drag.active && !ev.modifiers.control && !ev.modifiers.shift {
            // a plain click on empty space below the last row clears the selection
            if self.row_at(ev.position.y) >= self.entries.len() as isize {
                self.sel.clear();
            }
        }
        cx.notify();
    }

    /// Scroll the minimum amount needed to keep the focused row visible.
    fn scroll_into_view(&self) {
        let handle = self.scroll.0.borrow().base_handle.clone();
        let viewport = handle.bounds().size.height;
        let scrolled = -handle.offset().y;
        let top = px(self.sel.focus() as f32 * ROW_HEIGHT);
        let bottom = top + px(ROW_HEIGHT);
        if top < scrolled {
            self.scroll.scroll_to_item(self.sel.focus(), ScrollStrategy::Top);
        } else if bottom > scrolled + viewport {
            self.scroll.scroll_to_item(self.sel.focus(), ScrollStrategy::Bottom);
        }
    }

    /// The selected items as full paths (empty if nothing is selected).
    pub fn targets(&self) -> Vec<PathBuf> {
        self.sel
            .indices()
            .filter_map(|i| self.entries.get(i))
            .map(|e| self.dir.join(e.name.as_ref()))
            .collect()
    }

    // ---- view options --------------------------------------------------------------------

    fn set_sort(&mut self, key: SortKey, cx: &mut Context<Self>) {
        if self.sort_key == key {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_key = key;
            self.sort_asc = true;
        }
        self.rebuild_view();
        cx.notify();
    }
    fn on_cycle_sort(&mut self, _: &CycleSort, _: &mut Window, cx: &mut Context<Self>) {
        self.sort_key = self.sort_key.next();
        self.sort_asc = true;
        self.rebuild_view();
        cx.notify();
    }
    fn on_reverse_sort(&mut self, _: &ReverseSort, _: &mut Window, cx: &mut Context<Self>) {
        self.sort_asc = !self.sort_asc;
        self.rebuild_view();
        cx.notify();
    }
    fn on_toggle_view(&mut self, _: &ToggleView, _: &mut Window, cx: &mut Context<Self>) {
        self.compact = !self.compact;
        cx.notify();
    }
    fn on_col_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((col, x0, w0)) = self.col_drag else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.col_drag = None;
            return;
        }
        let w = (w0 + f32::from(x0 - ev.position.x)).clamp(48., 420.);
        self.col_w[col as usize] = w;
        cx.notify();
    }
    fn on_toggle_hidden(&mut self, _: &ToggleHidden, _: &mut Window, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        self.refresh(cx);
    }

    // ---- background jobs -----------------------------------------------------------------

    fn busy(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.job.is_some();
        if busy {
            self.error = Some("another operation is still running (Esc cancels it)".into());
            cx.notify();
        }
        busy
    }

    fn start_job(&mut self, job: Job, cx: &mut Context<Self>) {
        self.error = None;
        self.notice = None;
        self.job = Some(job);
        cx.notify();
    }

    /// Copy or move `paths` into this folder (used by Ctrl+V and F7/F8).
    pub fn start_transfer(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut Context<Self>) {
        self.start_transfer_into(paths, self.dir.clone(), cut, cx);
    }

    /// Copy or move `paths` into `dest` (this folder, or a sub-folder / tree node dropped on).
    pub fn start_transfer_into(&mut self, paths: Vec<PathBuf>, dest: PathBuf, cut: bool, cx: &mut Context<Self>) {
        if paths.is_empty() || self.busy(cx) {
            return;
        }
        let clashes = ops::conflicts(&paths, &dest, cut);
        if clashes.is_empty() {
            self.start_job(ops::spawn_transfer(paths, dest, cut, ops::Conflict::KeepBoth), cx);
            return;
        }
        let label = match clashes.as_slice() {
            [one] => format!("\"{}\"", one.file_name().unwrap_or_default().to_string_lossy()),
            many => format!("{} items", many.len()),
        };
        self.pending = Some((paths, cut, dest));
        self.open_prompt(PromptKind::Conflict, label, cx);
    }

    fn resolve_conflict(&mut self, policy: ops::Conflict, cx: &mut Context<Self>) {
        self.prompt = None;
        if let Some((paths, cut, dest)) = self.pending.take() {
            self.start_job(ops::spawn_transfer(paths, dest, cut, policy), cx);
        }
        cx.notify();
    }
    fn on_conflict_replace(&mut self, _: &ConflictReplace, _: &mut Window, cx: &mut Context<Self>) {
        self.resolve_conflict(ops::Conflict::Replace, cx);
    }
    fn on_conflict_skip(&mut self, _: &ConflictSkip, _: &mut Window, cx: &mut Context<Self>) {
        self.resolve_conflict(ops::Conflict::Skip, cx);
    }
    fn on_conflict_keep(&mut self, _: &ConflictKeep, _: &mut Window, cx: &mut Context<Self>) {
        self.resolve_conflict(ops::Conflict::KeepBoth, cx);
    }

    fn finish_job(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.job.take() else { return };
        let p = job.snapshot();
        let batch = ops::batch_for(job.kind, &p.results);
        if !batch.ops.is_empty() {
            cx.global_mut::<UndoStack>().push(batch);
        }
        if job.kind == JobKind::Move && p.errors.is_empty() && !p.cancelled {
            cx.set_global(FileClipboard::default());
            crate::sysclip::clear();
        }
        let verb = match job.kind {
            JobKind::Copy => "copied",
            JobKind::Move => "moved",
            JobKind::Trash => "moved to the recycle bin:",
            JobKind::Purge => "permanently deleted",
        };
        self.error = (!p.errors.is_empty()).then(|| p.errors.join("; ").into());
        self.notice = Some(if p.cancelled {
            format!("cancelled after {} item(s)", p.results.len()).into()
        } else {
            format!("{verb} {} item(s)", p.results.len()).into()
        });
        self.refresh(cx);

        match job.kind {
            JobKind::Copy | JobKind::Move => {
                // Select what arrived in this folder, like Explorer does after a paste.
                let arrived: HashSet<String> = p
                    .results
                    .iter()
                    .filter(|d| d.dst.parent() == Some(self.dir.as_path()))
                    .filter_map(|d| d.dst.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                let ix: Vec<usize> = (0..self.entries.len())
                    .filter(|&i| arrived.contains(self.entries[i].name.as_ref()))
                    .collect();
                if let Some(&first) = ix.first() {
                    self.sel.restore(ix, first, self.entries.len());
                    self.scroll_into_view();
                }
            }
            JobKind::Trash | JobKind::Purge => {
                if !self.entries.is_empty() {
                    let keep = self.sel.focus().min(self.entries.len() - 1);
                    self.sel.select_only(keep);
                }
            }
        }
        cx.notify();
    }

    // ---- clipboard / delete / undo --------------------------------------------------------

    fn set_clipboard(&mut self, cut: bool, cx: &mut Context<Self>) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        self.notice = Some(format!("{} {} item(s)", if cut { "cut" } else { "copied" }, paths.len()).into());
        self.error = None;
        crate::sysclip::write(&paths, cut);
        cx.set_global(FileClipboard { paths, cut });
        cx.notify();
    }
    fn on_copy(&mut self, _: &CopyEntry, _: &mut Window, cx: &mut Context<Self>) {
        self.set_clipboard(false, cx);
    }
    fn on_cut(&mut self, _: &CutEntry, _: &mut Window, cx: &mut Context<Self>) {
        self.set_clipboard(true, cx);
    }
    fn on_paste(&mut self, _: &PasteEntry, _: &mut Window, cx: &mut Context<Self>) {
        // Files copied in Explorer (or any app) win over our own clipboard when present.
        if let Some((paths, cut)) = crate::sysclip::read() {
            self.start_transfer(paths, cut, cx);
            return;
        }
        let Some(clip) = cx.try_global::<FileClipboard>().cloned() else { return };
        self.start_transfer(clip.paths, clip.cut, cx);
    }

    fn on_delete_to_trash(&mut self, _: &DeleteToTrash, _: &mut Window, cx: &mut Context<Self>) {
        let paths = self.targets();
        if paths.is_empty() || self.busy(cx) {
            return;
        }
        self.start_job(ops::spawn_trash(paths), cx);
    }

    fn delete_label(&self) -> Option<String> {
        let paths = self.targets();
        match paths.as_slice() {
            [] => None,
            [one] => Some(one.file_name().unwrap_or_default().to_string_lossy().into_owned()),
            many => Some(format!("{} items", many.len())),
        }
    }
    fn on_start_delete(&mut self, _: &StartDelete, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(label) = self.delete_label() {
            self.open_prompt(PromptKind::Delete, label, cx);
        }
    }
    fn on_start_permanent_delete(&mut self, _: &StartPermanentDelete, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(label) = self.delete_label() {
            self.open_prompt(PromptKind::DeletePermanent, label, cx);
        }
    }

    fn on_undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let Some(batch) = cx.global_mut::<UndoStack>().pop() else {
            self.notice = Some("nothing to undo".into());
            cx.notify();
            return;
        };
        match ops::undo(&batch) {
            Ok(_) => self.notice = Some(format!("undid: {}", batch.label).into()),
            Err(errors) => self.error = Some(format!("undo failed: {}", errors.join("; ")).into()),
        }
        self.refresh(cx);
    }

    fn push_undo(&self, cx: &mut Context<Self>, label: &str, ops: Vec<UndoOp>) {
        cx.global_mut::<UndoStack>().push(UndoBatch { label: label.to_string(), ops });
    }

    // ---- bookmarks and drives -------------------------------------------------------------

    fn open_picker(&mut self, title: &'static str, items: Vec<PathBuf>, is_bookmarks: bool, cx: &mut Context<Self>) {
        if items.is_empty() {
            self.notice = Some(format!("no {title}").into());
        } else {
            self.picker = Some(Picker { title, items, selected: 0, is_bookmarks });
        }
        self.error = None;
        cx.notify();
    }
    fn on_show_bookmarks(&mut self, _: &ShowBookmarks, _: &mut Window, cx: &mut Context<Self>) {
        let items = cx.global::<Bookmarks>().0.clone();
        self.open_picker("bookmarks", items, true, cx);
    }
    fn on_show_drives(&mut self, _: &ShowDrives, _: &mut Window, cx: &mut Context<Self>) {
        self.open_picker("drives", list_drives(), false, cx);
    }
    fn on_pick_next(&mut self, _: &PickNext, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.as_mut() {
            p.selected = (p.selected + 1).min(p.items.len() - 1);
            cx.notify();
        }
    }
    fn on_pick_prev(&mut self, _: &PickPrev, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.picker.as_mut() {
            p.selected = p.selected.saturating_sub(1);
            cx.notify();
        }
    }
    fn on_pick_confirm(&mut self, _: &PickConfirm, _: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.picker.take() else { return };
        let path = p.items[p.selected].clone();
        if path.is_dir() {
            self.navigate(path, None, cx);
        } else if p.title == "search results" && path.exists() {
            // show the folder containing the hit, with the hit selected
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                self.navigate(parent.to_path_buf(), Some(&name.to_string_lossy()), cx);
            }
        } else {
            self.error = Some(format!("{}: not available", path.display()).into());
        }
        cx.notify();
    }
    /// Apply `f` to the bookmark list and mirror the result into the open picker.
    fn edit_bookmarks(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Vec<PathBuf>, &mut usize)) {
        let Some(p) = self.picker.as_mut().filter(|p| p.is_bookmarks) else { return };
        let list = &mut cx.global_mut::<Bookmarks>().0;
        f(list, &mut p.selected);
        p.items = list.clone();
        save_bookmarks(cx);
        if p.items.is_empty() {
            self.picker = None;
        }
        cx.notify();
    }
    fn on_pick_remove(&mut self, _: &PickRemove, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_bookmarks(cx, |list, sel| {
            list.remove(*sel);
            *sel = (*sel).min(list.len().saturating_sub(1));
        });
    }
    fn on_pick_move_up(&mut self, _: &PickMoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_bookmarks(cx, |list, sel| {
            if *sel > 0 {
                list.swap(*sel, *sel - 1);
                *sel -= 1;
            }
        });
    }
    fn on_pick_move_down(&mut self, _: &PickMoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_bookmarks(cx, |list, sel| {
            if *sel + 1 < list.len() {
                list.swap(*sel, *sel + 1);
                *sel += 1;
            }
        });
    }

    // ---- prompt (path, filter, rename, new folder, bulk rename, confirmations) ------------

    fn open_prompt(&mut self, kind: PromptKind, text: String, cx: &mut Context<Self>) {
        self.prompt = Some(Prompt::new(kind, text));
        self.error = None;
        self.notice = None;
        cx.notify();
    }
    fn on_edit_path(&mut self, _: &EditPath, _: &mut Window, cx: &mut Context<Self>) {
        self.open_prompt(PromptKind::Path, self.dir.display().to_string(), cx);
    }
    fn on_start_search(&mut self, _: &StartSearch, _: &mut Window, cx: &mut Context<Self>) {
        self.open_prompt(PromptKind::Search, String::new(), cx);
    }
    fn run_search(&mut self, query: String, cx: &mut Context<Self>) {
        if query.trim().is_empty() {
            return;
        }
        let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (out, root) = (slot.clone(), self.dir.clone());
        std::thread::spawn(move || {
            let hits = crate::search::find(&root, &query, SEARCH_LIMIT);
            *out.lock().unwrap() = Some(hits);
        });
        self.search = Some(slot);
        self.notice = Some("searching…".into());
        cx.notify();
    }
    fn on_start_filter(&mut self, _: &StartFilter, _: &mut Window, cx: &mut Context<Self>) {
        self.open_prompt(PromptKind::Filter, self.filter.clone(), cx);
    }
    fn on_start_new_folder(&mut self, _: &StartNewFolder, _: &mut Window, cx: &mut Context<Self>) {
        self.open_prompt(PromptKind::NewFolder, String::new(), cx);
    }

    fn begin_bulk_rename(&mut self, cx: &mut Context<Self>) {
        if !self.sel.is_empty() {
            self.open_prompt(PromptKind::BulkRename, "=>".into(), cx);
            if let Some(p) = self.prompt.as_mut() {
                p.cursor = 0; // start typing the text to find
            }
        }
    }
    fn on_start_bulk_rename(&mut self, _: &StartBulkRename, _: &mut Window, cx: &mut Context<Self>) {
        self.begin_bulk_rename(cx);
    }
    /// F2: rename one item; with several selected it becomes a `find=>replace` bulk rename.
    fn on_start_rename(&mut self, _: &StartRename, _: &mut Window, cx: &mut Context<Self>) {
        match self.sel.len() {
            0 => {}
            1 => {
                let Some(entry) = self.sel.indices().next().and_then(|i| self.entries.get(i)).cloned() else { return };
                self.open_prompt(PromptKind::Rename, entry.name.to_string(), cx);
                if let Some(p) = self.prompt.as_mut() {
                    p.target = Some(self.dir.join(entry.name.as_ref()));
                    if !entry.is_dir {
                        // like Explorer, start editing before the extension
                        if let Some(dot) = entry.name.rfind('.').filter(|&i| i > 0) {
                            p.cursor = dot;
                        }
                    }
                }
            }
            _ => self.begin_bulk_rename(cx),
        }
    }

    fn on_prompt_cancel(&mut self, _: &PromptCancel, _: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        self.menu = None;
        self.pending = None;
        if self.prompt.as_ref().is_some_and(|p| p.kind == PromptKind::Filter) {
            self.filter.clear();
            self.rebuild_view();
        }
        self.prompt = None;
        cx.notify();
    }
    fn edit_prompt(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Prompt)) {
        if let Some(p) = self.prompt.as_mut() {
            f(p);
            if p.kind == PromptKind::Filter {
                self.filter = p.text.clone();
                self.rebuild_view();
            }
            cx.notify();
        }
    }
    fn on_prompt_backspace(&mut self, _: &PromptBackspace, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, Prompt::backspace);
    }
    fn on_prompt_delete(&mut self, _: &PromptDelete, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, Prompt::delete);
    }
    fn on_prompt_left(&mut self, _: &PromptLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, |p| p.cursor = p.prev_boundary());
    }
    fn on_prompt_right(&mut self, _: &PromptRight, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, |p| p.cursor = p.next_boundary());
    }
    fn on_prompt_home(&mut self, _: &PromptHome, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, |p| p.cursor = 0);
    }
    fn on_prompt_end(&mut self, _: &PromptEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.edit_prompt(cx, |p| p.cursor = p.text.len());
    }
    fn on_prompt_paste(&mut self, _: &PromptPaste, _: &mut Window, cx: &mut Context<Self>) {
        // Single-line field: newlines become spaces.
        let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
        let text = text.replace(['\r', '\n'], " ");
        self.edit_prompt(cx, |p| p.insert(&text));
    }
    /// Typed characters go to the open prompt, or (Explorer profile) to type-ahead search.
    fn on_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if k.modifiers.control || k.modifiers.platform || k.modifiers.alt {
            return;
        }
        let Some(ch) = k.key_char.clone().filter(|c| !c.chars().any(char::is_control)) else { return };
        match &self.prompt {
            Some(p) if p.kind.is_confirm() => {}
            Some(_) => {} // text prompts receive characters through the IME input handler
            None if self.picker.is_none() && *cx.global::<Profile>() == Profile::Explorer => self.type_ahead(&ch, cx),
            None => {}
        }
    }

    fn prompt_label(kind: PromptKind) -> &'static str {
        match kind {
            PromptKind::Filter => "Filter: ",
            PromptKind::Search => "Search below here: ",
            PromptKind::Rename => "Rename: ",
            PromptKind::NewFolder => "New folder: ",
            PromptKind::BulkRename => "Rename (find=>replace): ",
            _ => "",
        }
    }

    fn valid_name(name: &str) -> bool {
        !(name.is_empty() || name.contains(['/', '\\']) || name == "." || name == "..")
    }

    /// Re-read the folder and put the selection on `name`.
    fn reload_and_select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.refresh(cx);
        if let Some(ix) = self.entries.iter().position(|e| e.name.as_ref() == name) {
            self.sel.select_only(ix);
            self.scroll_into_view();
        }
    }

    fn on_prompt_confirm(&mut self, _: &PromptConfirm, _: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.prompt.take() else { return };
        let input = prompt.text.trim().to_string();
        match prompt.kind {
            PromptKind::Filter => {} // already applied live
            PromptKind::Search => self.run_search(input, cx),
            PromptKind::BulkRename => self.bulk_rename(&prompt.text, cx),
            PromptKind::Path => self.navigate(PathBuf::from(&input), None, cx),
            PromptKind::Rename => {
                let Some(from) = prompt.target else { return };
                if !Self::valid_name(&input) {
                    self.error = Some(format!("invalid name: {input:?}").into());
                } else if from.file_name().is_some_and(|n| n == input.as_str()) {
                    // unchanged
                } else {
                    let to = self.dir.join(&input);
                    let result = if to.exists() {
                        Err(std::io::Error::other("already exists"))
                    } else {
                        guard::rename(&from, &to)
                    };
                    match result {
                        Ok(()) => {
                            self.push_undo(cx, "rename", vec![UndoOp::Rename { from, to }]);
                            self.reload_and_select(&input, cx);
                        }
                        Err(e) => self.error = Some(format!("{input}: {e}").into()),
                    }
                }
            }
            PromptKind::NewFolder => {
                if !Self::valid_name(&input) {
                    self.error = Some(format!("invalid name: {input:?}").into());
                } else {
                    let path = self.dir.join(&input);
                    let result = if path.exists() {
                        Err(std::io::Error::other("already exists"))
                    } else {
                        guard::create_dir(&path)
                    };
                    match result {
                        Ok(()) => {
                            self.push_undo(cx, "new folder", vec![UndoOp::Created { path }]);
                            self.reload_and_select(&input, cx);
                        }
                        Err(e) => self.error = Some(format!("{input}: {e}").into()),
                    }
                }
            }
            PromptKind::Delete => {
                let paths = self.targets();
                if !paths.is_empty() && !self.busy(cx) {
                    self.start_job(ops::spawn_trash(paths), cx);
                }
            }
            PromptKind::Conflict => {} // answered with r / s / k, never confirmed
            PromptKind::DeletePermanent => {
                let paths = self.targets();
                if !paths.is_empty() && !self.busy(cx) {
                    self.start_job(ops::spawn_purge(paths), cx);
                }
            }
        }
        cx.notify();
    }

    /// Rename every selected item by replacing `find` with `replace`; validated up front, all or nothing.
    fn bulk_rename(&mut self, spec: &str, cx: &mut Context<Self>) {
        let Some((find, replace)) = spec.split_once("=>") else {
            self.error = Some("use  find=>replace".into());
            return;
        };
        if find.is_empty() {
            self.error = Some("the text to find is empty".into());
            return;
        }
        let existing: HashSet<&str> = self.all.iter().map(|e| e.name.as_ref()).collect();
        let mut plan: Vec<(String, String)> = Vec::new();
        for path in self.targets() {
            let old = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let new = old.replace(find, replace);
            if new == old {
                continue;
            }
            if !Self::valid_name(&new) {
                self.error = Some(format!("invalid name: {new:?}").into());
                return;
            }
            if existing.contains(new.as_str()) || plan.iter().any(|(_, n)| *n == new) {
                self.error = Some(format!("{new}: would collide with an existing name").into());
                return;
            }
            plan.push((old, new));
        }
        if plan.is_empty() {
            self.notice = Some("nothing to rename".into());
            return;
        }
        let mut done = Vec::new();
        let mut error = None;
        for (old, new) in &plan {
            let (from, to) = (self.dir.join(old), self.dir.join(new));
            match guard::rename(&from, &to) {
                Ok(()) => done.push(UndoOp::Rename { from, to }),
                Err(e) => {
                    error = Some(format!("{old}: {e}"));
                    break;
                }
            }
        }
        let renamed = done.len();
        self.push_undo(cx, "rename", done);
        let first = plan.first().map(|(_, n)| n.clone()).unwrap_or_default();
        self.reload_and_select(&first, cx);
        match error {
            Some(e) => self.error = Some(e.into()),
            None => self.notice = Some(format!("renamed {renamed} item(s)").into()),
        }
    }
}

impl Focusable for Explorer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Explorer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.contains_focused(window, cx);
        let editing = self.prompt.is_some();
        let ctx = match &self.prompt {
            None if self.menu.is_some() => "Menu",
            None if self.picker.is_some() => "Picker",
            None => "Explorer",
            Some(p) if p.kind == PromptKind::Conflict => "Conflict",
            Some(p) if p.kind.is_confirm() => "Confirm",
            Some(_) => "Prompt",
        };
        let arrow = if self.sort_asc { " ▲" } else { " ▼" };
        let head = |label: &'static str, key: SortKey, cx: &mut Context<Self>| {
            div()
                .id(label)
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|d| d.text_color(rgb(theme().strong)))
                .child(SharedString::from(if self.sort_key == key {
                    format!("{label}{arrow}")
                } else {
                    label.to_string()
                }))
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if ev.standard_click() {
                        this.set_sort(key, cx);
                    }
                }))
        };
        let col_cell = |col: Col, w: f32, right: bool, label: gpui::Stateful<gpui::Div>, cx: &mut Context<Self>| {
            div()
                .relative()
                .w(px(w))
                .flex_none()
                .flex()
                .when(right, |d| d.justify_end())
                .child(label)
                .child(
                    div()
                        .id(("col-handle", col as usize))
                        .absolute()
                        .left(px(-4.))
                        .top_0()
                        .h_full()
                        .w(px(8.))
                        .cursor_col_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                this.col_drag = Some((col, ev.position.x, this.col_w[col as usize]));
                                cx.stop_propagation();
                            }),
                        ),
                )
        };
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(24.))
            .text_sm()
            .text_color(rgb(theme().dim))
            .bg(rgb(theme().panel))
            .border_b_1()
            .border_color(rgb(theme().border))
            .child(div().w(px(ICON_W)).flex_none())
            .child(div().flex_1().min_w_0().child(head("Name", SortKey::Name, cx)))
            .when(!self.compact, |d| {
                d.child(col_cell(Col::Size, self.col_w[0], true, head("Size", SortKey::Size, cx), cx))
                    .child(col_cell(Col::Type, self.col_w[1], false, head("Type", SortKey::Type, cx), cx))
                    .child(col_cell(Col::Date, self.col_w[2], false, head("Modified", SortKey::Modified, cx), cx))
            });
        let nav_button = |id: &'static str, glyph: &'static str, enabled: bool, cx: &mut Context<Self>,
                          act: fn(&mut Self, &mut Context<Self>)| {
            div()
                .id(id)
                .font_family(model::ICON_FONT)
                .text_size(px(13.))
                .w(px(26.))
                .h(px(24.))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_color(if enabled { rgb(theme().text) } else { rgb(theme().disabled) })
                .when(enabled, |d| d.cursor_pointer().hover(|d| d.bg(rgb(theme().hover2))))
                .child(glyph)
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    if enabled && ev.standard_click() {
                        act(this, cx);
                    }
                }))
        };
        let crumbs = crate::crumbs::breadcrumbs(&self.dir);
        let last = crumbs.len().saturating_sub(1);
        let mut bar = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .bg(rgb(theme().panel))
            .border_b_2()
            .border_color(rgb(if focused { theme().accent } else { theme().border }))
            .child(nav_button("nav-back", "\u{f060}", self.history.can_back(), cx, Self::go_back))
            .child(nav_button("nav-fwd", "\u{f061}", self.history.can_forward(), cx, Self::go_forward))
            .child(nav_button("nav-up", "\u{f062}", self.dir.parent().is_some(), cx, Self::go_up));
        let mut trail = div()
            .id("crumbs")
            .flex_1()
            .min_w_0()
            .h(px(24.))
            .flex()
            .items_center()
            .overflow_hidden()
            .px_1()
            .rounded_sm()
            .bg(rgb(theme().bg))
            .whitespace_nowrap()
            .cursor_text()
            // a click on the empty part of the bar edits the path, as in Explorer
            .on_click(cx.listener(|this, ev: &ClickEvent, window, cx| {
                if ev.standard_click() {
                    this.on_edit_path(&EditPath, window, cx);
                }
            }));
        // Long paths keep the last few segments visible (the current folder matters most).
        const SHOWN: usize = 3;
        let skip = crumbs.len().saturating_sub(SHOWN);
        if skip > 0 {
            trail = trail.child(div().px_0p5().font_family(model::ICON_FONT).text_size(px(11.)).text_color(rgb(theme().mute)).child("\u{f141}"));
        }
        for (i, (label, target)) in crumbs.into_iter().enumerate().skip(skip) {
            if i > 0 {
                trail = trail.child(div().px_0p5().font_family(model::ICON_FONT).text_size(px(11.)).text_color(rgb(theme().mute)).child("\u{f105}"));
            }
            trail = trail.child(
                div()
                    .id(("crumb", i))
                    .px_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme().hover2)))
                    .when(i == last, |d| d.text_color(rgb(theme().strong)))
                    .child(SharedString::from(label))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        window.focus(&this.focus_handle);
                        if ev.standard_click() && target != this.dir {
                            this.navigate(target.clone(), None, cx);
                        }
                        cx.stop_propagation();
                    })),
            );
        }
        if !self.filter.is_empty() {
            trail = trail.child(
                div().pl_3().text_color(rgb(theme().filter)).child(SharedString::from(format!("[filter: {}]", self.filter))),
            );
        }
        bar = bar.child(trail);
        let all_selected = self.targets();
        let list = uniform_list(
            "entries",
            self.entries.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                range
                    .map(|ix| {
                        let e = &this.entries[ix];
                        let is_sel = this.sel.contains(ix);
                        let is_focus = focused && ix == this.sel.focus();
                        let row_path = this.dir.join(e.name.as_ref());
                        let drag_paths = if is_sel { all_selected.clone() } else { vec![row_path.clone()] };
                        let drag_label = if drag_paths.len() == 1 { e.name.to_string() } else { format!("{} items", drag_paths.len()) };
                        div()
                            .id(ix)
                            .when(e.is_dir, |d| {
                                let (p1, p2) = (row_path.clone(), row_path.clone());
                                d.drag_over::<DragFiles>(|s, _, _, _| s.bg(rgb(theme().accent_bg)))
                                    .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(rgb(theme().accent_bg)))
                                    .on_drop(cx.listener(move |this, f: &DragFiles, window, cx| {
                                        this.drop_files(&f.paths, p1.clone(), window.modifiers().control, cx)
                                    }))
                                    .on_drop(cx.listener(move |this, f: &ExternalPaths, _, cx| {
                                        this.start_transfer_into(f.paths().to_vec(), p2.clone(), false, cx)
                                    }))
                            })
                            .w_full()
                            .h(px(ROW_HEIGHT))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded_sm()
                            .border_1()
                            .border_color(if is_focus && !is_sel { rgb(theme().focus_ring) } else { rgb(theme().bg) })
                            .when(!is_sel, |d| d.hover(|d| d.bg(rgb(theme().hover))))
                            .when(is_sel, |d| d.bg(if focused { rgb(theme().sel) } else { rgb(theme().sel_idle) }))
                            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| this.on_row_click(ix, ev, cx)))
                            .text_color(if e.is_dir { rgb(theme().dir) } else { rgb(theme().text) })
                            // Name column: only the icon + name can be dragged; the blank space to
                            // their right starts a rubber band, as in Explorer.
                            .child(
                                div().flex_1().min_w_0().flex().items_center().child(
                                    div()
                                        .id(("name", ix))
                                        .max_w_full()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .overflow_hidden()
                                        .on_drag(DragFiles { paths: drag_paths }, move |_, _, _, cx| {
                                            cx.new(|_| DragLabel(drag_label.clone()))
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, _| this.name_press = true),
                                        )
                                        .child(
                                            div()
                                                .w(px(ICON_W))
                                                .flex_none()
                                                .font_family(model::ICON_FONT)
                                                .text_size(px(17.))
                                                .text_color(rgb(match model::icon_for(e).1 {
                                                    0xd4d4d4 => theme().text,
                                                    c => c,
                                                }))
                                                .child(model::icon_for(e).0),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(e.name.clone()),
                                        ),
                                ),
                            )
                            .when(!this.compact, |d| {
                                d.child(
                                    div()
                                        .w(px(this.col_w[0]))
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_right()
                                        .text_sm()
                                        .text_color(rgb(theme().faint))
                                        .child(e.size.map(format_size).unwrap_or_default()),
                                )
                                .child(
                                    div()
                                        .w(px(this.col_w[1]))
                                        .flex_none()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_sm()
                                        .text_color(rgb(theme().faint))
                                        .child(SharedString::from(model::type_label(e))),
                                )
                                .child(
                                    div()
                                        .w(px(this.col_w[2]))
                                        .flex_none()
                                        .whitespace_nowrap()
                                        .text_sm()
                                        .text_color(rgb(theme().faint))
                                        .child(e.modified.map(format_time).unwrap_or_default()),
                                )
                            })
                    })
                    .collect()
            }),
        )
        .track_scroll(self.scroll.clone())
        .size_full();
        // Rubber-band rectangle (window coordinates -> relative to the list area).
        let empty_msg = (self.entries.is_empty() && self.picker.is_none()).then(|| {
            if self.filter.is_empty() { "This folder is empty" } else { "No items match the filter" }
        });
        let band = self.drag.as_ref().filter(|d| d.active).map(|d| {
            let origin = self.scroll.0.borrow().base_handle.bounds().origin;
            let (x0, x1) = (d.start_win.x.min(d.cur_win.x), d.start_win.x.max(d.cur_win.x));
            // the start edge follows the content as the list scrolls
            let start_y = origin.y + self.scroll.0.borrow().base_handle.offset().y + d.start_content_y;
            let (y0, y1) = (start_y.min(d.cur_win.y), start_y.max(d.cur_win.y));
            let list_h = self.scroll.0.borrow().base_handle.bounds().size.height;
            let (top, bottom) = ((y0 - origin.y).max(px(0.)), (y1 - origin.y).min(list_h));
            (x0 - origin.x, top, x1 - x0, (bottom - top).max(px(0.)))
        });
        let list_area = div()
            .id("list-area")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_list_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_context_menu))
            .on_mouse_move(cx.listener(Self::on_list_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_list_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_list_mouse_up))
            .on_drop(cx.listener(|this, f: &DragFiles, window, cx| {
                this.drop_files(&f.paths, this.dir.clone(), window.modifiers().control, cx)
            }))
            .on_drop(cx.listener(|this, f: &ExternalPaths, _, cx| {
                this.start_transfer_into(f.paths().to_vec(), this.dir.clone(), false, cx)
            }))
            .child(list)
            .when_some(empty_msg, |d, m| {
                d.child(div().absolute().top(px(24.)).w_full().flex().justify_center().text_color(rgb(theme().mute)).child(m))
            })
            .when_some(band, |d, (x, y, w, h)| {
                d.child(
                    div()
                        .absolute()
                        .left(x)
                        .top(y)
                        .w(w)
                        .h(h)
                        .bg(rgba(theme().band_fill))
                        .border_1()
                        .border_color(rgba(theme().band_edge)),
                )
            });

        let ime_entity = cx.entity();
        let ime_focus = self.focus_handle.clone();
        let prompt_edit = self.prompt.as_ref().filter(|p| !p.kind.is_confirm()).map(|p| {
            let mut row = div()
                .relative()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .child(SharedString::from(Self::prompt_label(p.kind)));
            for (text, composing) in p.segments() {
                row = row.child(div().when(composing, |d| d.underline()).child(SharedString::from(text)));
            }
            row.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&ime_focus, ElementInputHandler::new(bounds, ime_entity.clone()), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
        });
        let menu_el = self.menu.as_ref().map(|m| {
            let mut col = div()
                .id("context-menu")
                .occlude()
                .min_w(px(190.))
                .py_1()
                .bg(rgb(theme().menu))
                .border_1()
                .border_color(rgb(theme().border_strong))
                .rounded_md()
                .shadow_lg()
                .text_color(rgb(theme().text))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }));
            for (i, it) in m.items.iter().enumerate() {
                let action = it.action.boxed_clone();
                col = col.child(
                    div()
                        .id(("menu-item", i))
                        .flex()
                        .justify_between()
                        .gap_6()
                        .px_3()
                        .h(px(26.))
                        .items_center()
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(theme().accent_bg)))
                        .child(it.label)
                        .child(div().text_sm().text_color(rgb(theme().dim)).child(it.hint))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.menu = None;
                            window.focus(&this.focus_handle);
                            window.dispatch_action(action.boxed_clone(), cx);
                            cx.notify();
                        })),
                );
            }
            deferred(anchored().position(m.pos).snap_to_window().child(col)).with_priority(1)
        });
        let progress = self.job.as_ref().map(|j| (j.kind, j.snapshot()));
        let sel_bytes: u64 = self.sel.indices().filter_map(|i| self.entries.get(i)).filter_map(|e| e.size).sum();
        let mut status = format!("{} items", self.entries.len());
        if !self.sel.is_empty() {
            status.push_str(&format!("  ·  {} selected", self.sel.len()));
            if sel_bytes > 0 {
                status.push_str(&format!("  {}", format_size(sel_bytes)));
            }
        }
        if self.show_hidden {
            status.push_str("  ·  hidden shown");
        }

        div()
            .key_context(ctx)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_select_next))
            .on_action(cx.listener(Self::on_select_prev))
            .on_action(cx.listener(Self::on_select_first))
            .on_action(cx.listener(Self::on_select_last))
            .on_action(cx.listener(Self::on_page_down))
            .on_action(cx.listener(Self::on_page_up))
            .on_action(cx.listener(Self::on_extend_next))
            .on_action(cx.listener(Self::on_extend_prev))
            .on_action(cx.listener(Self::on_extend_first))
            .on_action(cx.listener(Self::on_extend_last))
            .on_action(cx.listener(Self::on_extend_page_down))
            .on_action(cx.listener(Self::on_extend_page_up))
            .on_action(cx.listener(Self::on_focus_next))
            .on_action(cx.listener(Self::on_focus_prev))
            .on_action(cx.listener(Self::on_select_focused))
            .on_action(cx.listener(Self::on_toggle_focused))
            .on_action(cx.listener(Self::on_toggle_mark))
            .on_action(cx.listener(Self::on_select_all))
            .on_action(cx.listener(Self::on_clear_selection))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(Self::on_go_parent))
            .on_action(cx.listener(Self::on_go_back))
            .on_action(cx.listener(Self::on_go_forward))
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_toggle_hidden))
            .on_action(cx.listener(Self::on_toggle_view))
            .on_mouse_move(cx.listener(Self::on_col_move))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.col_drag = None))
            .on_action(cx.listener(Self::on_cycle_sort))
            .on_action(cx.listener(Self::on_reverse_sort))
            .on_action(cx.listener(Self::on_edit_path))
            .on_action(cx.listener(Self::on_start_filter))
            .on_action(cx.listener(Self::on_start_search))
            .on_action(cx.listener(Self::on_start_rename))
            .on_action(cx.listener(Self::on_start_bulk_rename))
            .on_action(cx.listener(Self::on_start_new_folder))
            .on_action(cx.listener(Self::on_delete_to_trash))
            .on_action(cx.listener(Self::on_start_delete))
            .on_action(cx.listener(Self::on_start_permanent_delete))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_cut))
            .on_action(cx.listener(Self::on_paste))
            .on_action(cx.listener(Self::on_undo))
            .on_action(cx.listener(Self::on_show_bookmarks))
            .on_action(cx.listener(Self::on_show_drives))
            .on_action(cx.listener(Self::on_pick_next))
            .on_action(cx.listener(Self::on_pick_prev))
            .on_action(cx.listener(Self::on_pick_confirm))
            .on_action(cx.listener(Self::on_pick_remove))
            .on_action(cx.listener(Self::on_pick_move_up))
            .on_action(cx.listener(Self::on_pick_move_down))
            .on_action(cx.listener(Self::on_prompt_confirm))
            .on_action(cx.listener(Self::on_conflict_replace))
            .on_action(cx.listener(Self::on_conflict_skip))
            .on_action(cx.listener(Self::on_conflict_keep))
            .on_action(cx.listener(Self::on_prompt_cancel))
            .on_action(cx.listener(Self::on_prompt_backspace))
            .on_action(cx.listener(Self::on_prompt_delete))
            .on_action(cx.listener(Self::on_prompt_left))
            .on_action(cx.listener(Self::on_prompt_right))
            .on_action(cx.listener(Self::on_prompt_home))
            .on_action(cx.listener(Self::on_prompt_end))
            .on_action(cx.listener(Self::on_prompt_paste))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, _| window.focus(&this.focus_handle)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Back), cx.listener(|this, _, _, cx| this.go_back(cx)))
            .on_mouse_down(MouseButton::Navigate(NavigationDirection::Forward), cx.listener(|this, _, _, cx| this.go_forward(cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme().bg))
            .text_color(rgb(theme().text))
            .when(self.prompt.is_none(), |d| d.child(bar))
            .when(self.prompt.is_some(), |d| d.child(
                div()
                    .px_3()
                    .py_2()
                    .bg(rgb(theme().panel))
                    .border_b_1()
                    .border_color(rgb(theme().border))
                    .text_color(if editing { rgb(theme().strong) } else { rgb(theme().text) })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when_some(prompt_edit, |d, el| d.child(el))
                    .when(self.prompt.as_ref().is_none_or(|p| p.kind.is_confirm()), |d| d.child(SharedString::from(match &self.prompt {
                        Some(p) if p.kind == PromptKind::Delete => {
                            format!("Move \"{}\" to the recycle bin?  y / n", p.text)
                        }
                        Some(p) if p.kind == PromptKind::Conflict => {
                            format!("{} exists: r replace · s skip · k keep both", p.text)
                        }
                        Some(p) if p.kind == PromptKind::DeletePermanent => {
                            format!("PERMANENTLY delete \"{}\"? This cannot be undone.  y / n", p.text)
                        }
                        Some(p) => {
                            let label = match p.kind {
                                PromptKind::Path => "",
                                PromptKind::Filter => "Filter: ",
                                PromptKind::Search => "Search: ",
                                PromptKind::Rename => "Rename: ",
                                PromptKind::NewFolder => "New folder: ",
                                PromptKind::BulkRename => "Rename (find=>replace): ",
                                PromptKind::Delete | PromptKind::DeletePermanent | PromptKind::Conflict => unreachable!(),
                            };
                            format!("{label}{}▏{}", &p.text[..p.cursor], &p.text[p.cursor..])
                        }
                        None if !self.filter.is_empty() => {
                            format!("{}   [filter: {}]", self.dir.display(), self.filter)
                        }
                        None => self.dir.display().to_string(),
                    })))))
            .when(self.picker.is_none(), |d| d.child(header).child(list_area))
            .when_some(menu_el, |d, m| d.child(m))
            .when_some(self.picker.as_ref(), |d, p| {
                d.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .px_3()
                                .h(px(24.))
                                .flex()
                                .items_center()
                                .text_sm()
                                .text_color(rgb(theme().dim))
                                .child(SharedString::from(format!(
                                    "{} — Enter go · Esc close{}",
                                    p.title,
                                    if p.is_bookmarks { " · Del remove · Ctrl-↑/↓ reorder" } else { "" }
                                ))),
                        )
                        .children(p.items.iter().enumerate().skip(p.selected.saturating_sub(10)).take(40).map(|(i, path)| {
                            let is_search = p.title == "search results";
                            let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                            // search hits: file name, then the folder relative to where the search started
                            let place = if is_search {
                                let rel = path.parent().and_then(|d| d.strip_prefix(&self.dir).ok()).map(|r| r.display().to_string());
                                match rel.as_deref() {
                                    Some("") => ".".to_string(),
                                    Some(r) => r.to_string(),
                                    None => path.parent().map(|d| d.display().to_string()).unwrap_or_default(),
                                }
                            } else {
                                String::new()
                            };
                            div()
                                .h(px(ROW_HEIGHT))
                                .mx_1()
                                .px_2()
                                .rounded_sm()
                                .flex()
                                .items_center()
                                .gap_3()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .when(i == p.selected, |d| d.bg(rgb(theme().sel)))
                                .when(i != p.selected, |d| d.hover(|d| d.bg(rgb(theme().hover))))
                                .child(div().w(px(28.)).flex_none().text_sm().text_color(rgb(theme().mute)).child(SharedString::from(format!("{}", i + 1))))
                                .child(SharedString::from(if is_search { name } else { path.display().to_string() }))
                                .when(is_search, |d| d.child(div().text_sm().text_color(rgb(theme().faint)).child(SharedString::from(place))))
                        })),
                )
            })
            .when_some(self.error.clone(), |d, err| {
                d.child(
                    div()
                        .mx_2()
                        .mb_1()
                        .px_3()
                        .py_1()
                        .rounded_sm()
                        .border_l_2()
                        .border_color(rgb(theme().error))
                        .bg(rgb(theme().panel))
                        .text_color(rgb(theme().error))
                        .child(SharedString::from(format!("⚠ {err}"))),
                )
            })
            .when_some(self.notice.clone(), |d, msg| {
                d.child(
                    div()
                        .mx_2()
                        .mb_1()
                        .px_3()
                        .py_1()
                        .rounded_sm()
                        .border_l_2()
                        .border_color(rgb(theme().notice))
                        .bg(rgb(theme().panel))
                        .text_color(rgb(theme().notice))
                        .child(SharedString::from(format!("✓ {msg}"))),
                )
            })
            .when_some(progress, |d, (kind, p)| {
                let verb = match kind {
                    JobKind::Copy => "Copying",
                    JobKind::Move => "Moving",
                    JobKind::Trash => "Deleting",
                    JobKind::Purge => "Deleting permanently",
                };
                d.child(
                    div()
                        .px_3()
                        .py_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(SharedString::from(format!(
                            "{verb} {}/{} — {}   (Esc to cancel)",
                            p.done_items.min(p.total_items),
                            p.total_items,
                            p.current
                        )))
                        .child(
                            div()
                                .h(px(4.))
                                .w_full()
                                .bg(rgb(theme().border))
                                .child(div().h_full().bg(rgb(0x0e9b4f)).w(relative(p.fraction()))),
                        ),
                )
            })
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .when(focused, |d| d.bg(rgb(0x007acc)).text_color(rgb(0xffffff)))
                    .when(!focused, |d| d.bg(rgb(theme().panel)).text_color(rgb(theme().dim)))
                    .child(SharedString::from(status)),
            )
    }
}

/// Text input for the open prompt (rename, path, filter ...) so IMEs can compose Japanese text.
impl EntityInputHandler for Explorer {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        adjusted: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let p = self.prompt.as_ref()?;
        let (a, b) = (p.byte_of(range.start), p.byte_of(range.end));
        *adjusted = Some(p.utf16_of(a)..p.utf16_of(b));
        Some(p.text[a..b].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let p = self.prompt.as_ref()?;
        let at = p.utf16_of(p.cursor);
        Some(UTF16Selection { range: at..at, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<std::ops::Range<usize>> {
        let p = self.prompt.as_ref()?;
        p.marked.as_ref().map(|m| p.utf16_of(m.start)..p.utf16_of(m.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.prompt.as_mut() {
            p.marked = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Control characters (Enter, Tab ...) are actions, never text.
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.edit_prompt(cx, |p| p.ime_replace(range, &clean));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        new_text: &str,
        sel: Option<std::ops::Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_prompt(cx, |p| p.ime_mark(range, new_text, sel));
    }

    fn bounds_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        element_bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Rough caret position (the prompt line uses a proportional font): enough to place the
        // IME candidate window next to the text being typed.
        let p = self.prompt.as_ref()?;
        let label = Self::prompt_label(p.kind).chars().count() as f32 * 8.0;
        let upto = p.byte_of(range.start);
        let width: f32 = p.text[..upto].chars().map(|c| if c.is_ascii() { 8.0 } else { 15.0 }).sum();
        let origin = element_bounds.origin + gpui::point(px(label + width), px(0.));
        Some(Bounds::new(origin, gpui::size(px(2.), element_bounds.size.height)))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}
