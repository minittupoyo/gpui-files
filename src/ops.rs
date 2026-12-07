//! File operations that run off the UI thread, plus the undo log.
//!
//! A [`Job`] copies, moves or recycles items on a worker thread. The UI polls
//! [`Job::snapshot`] for progress and can [`Job::cancel`]. Everything goes through
//! [`crate::guard`], so the sandbox applies here too.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::guard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Copy,
    Move,
    Trash,
    /// Permanent delete (no recycle bin, not undoable).
    Purge,
}

/// One finished item: `src` → `dst` (for `Trash` both are the original path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub src: PathBuf,
    pub dst: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub total_items: usize,
    pub done_items: usize,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub current: String,
    pub finished: bool,
    pub cancelled: bool,
    pub errors: Vec<String>,
    pub results: Vec<Done>,
}

impl Progress {
    /// 0.0..=1.0, by bytes when known, otherwise by item count.
    pub fn fraction(&self) -> f32 {
        if self.total_bytes > 0 {
            (self.done_bytes as f32 / self.total_bytes as f32).clamp(0.0, 1.0)
        } else if self.total_items > 0 {
            (self.done_items as f32 / self.total_items as f32).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

pub struct Job {
    pub kind: JobKind,
    shared: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn snapshot(&self) -> Progress {
        self.shared.lock().unwrap().clone()
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn is_finished(&self) -> bool {
        self.shared.lock().unwrap().finished
    }
}

fn spawn(kind: JobKind, work: impl FnOnce(&Mutex<Progress>, &AtomicBool) + Send + 'static) -> Job {
    let shared = Arc::new(Mutex::new(Progress::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    let (s, c) = (shared.clone(), cancel.clone());
    std::thread::spawn(move || {
        work(&s, &c);
        s.lock().unwrap().finished = true;
    });
    Job { kind, shared, cancel }
}

/// What to do when an item of the same name is already in the destination folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// "name (copy)" next to the existing one.
    KeepBoth,
    /// Move the existing item to the recycle bin, then put the new one in its place.
    Replace,
    /// Leave the existing item and skip the new one.
    Skip,
}

/// Names from `srcs` that already exist in `dst_dir` (excluding a cut into the folder it is already in).
pub fn conflicts(srcs: &[PathBuf], dst_dir: &Path, cut: bool) -> Vec<PathBuf> {
    srcs.iter()
        .filter(|s| !(cut && s.parent() == Some(dst_dir)))
        .filter(|s| s.parent() != Some(dst_dir)) // copying onto itself always keeps both
        .filter(|s| s.file_name().is_some_and(|n| dst_dir.join(n).exists()))
        .cloned()
        .collect()
}

pub fn spawn_transfer(srcs: Vec<PathBuf>, dst_dir: PathBuf, cut: bool, policy: Conflict) -> Job {
    let kind = if cut { JobKind::Move } else { JobKind::Copy };
    spawn(kind, move |p, c| run_transfer(&srcs, &dst_dir, cut, policy, p, c))
}

pub fn spawn_trash(paths: Vec<PathBuf>) -> Job {
    spawn(JobKind::Trash, move |p, c| run_trash(&paths, p, c))
}

pub fn spawn_purge(paths: Vec<PathBuf>) -> Job {
    spawn(JobKind::Purge, move |p, c| run_purge(&paths, p, c))
}

/// Pick `name`, or `name (copy)`, `name (copy 2)`, ... whichever doesn't exist in `dir`.
pub fn unique_path(dir: &Path, name: &OsStr) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let as_path = Path::new(name);
    let stem = as_path.file_stem().unwrap_or(name).to_string_lossy().into_owned();
    let ext = as_path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (1..)
        .map(|n| {
            let tag = if n == 1 { "copy".to_string() } else { format!("copy {n}") };
            dir.join(format!("{stem} ({tag}){ext}"))
        })
        .find(|p| !p.exists())
        .unwrap()
}

/// Total size of the files under `path` (0 for anything unreadable).
pub fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if meta.is_dir() {
        fs::read_dir(path)
            .map(|rd| rd.flatten().map(|e| tree_size(&e.path())).sum())
            .unwrap_or(0)
    } else {
        meta.len()
    }
}

struct Ctx<'a> {
    shared: &'a Mutex<Progress>,
    cancel: &'a AtomicBool,
}

impl Ctx<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn add_bytes(&self, n: u64) {
        self.shared.lock().unwrap().done_bytes += n;
    }
}

/// Copy a file or tree. `Ok(false)` means cancelled (partial output is already cleaned up).
fn copy_tree(src: &Path, dst: &Path, ctx: &Ctx) -> io::Result<bool> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::other("symbolic links are not copied"));
    }
    if meta.is_dir() {
        guard::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            if !copy_tree(&entry.path(), &dst.join(entry.file_name()), ctx)? {
                return Ok(false);
            }
        }
        Ok(true)
    } else {
        guard::copy_chunked(src, dst, &mut |n| {
            ctx.add_bytes(n);
            !ctx.cancelled()
        })
    }
}

pub(crate) fn remove_any(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() { guard::remove_dir_all(path) } else { guard::remove_file(path) }
}

pub(crate) fn run_transfer(srcs: &[PathBuf], dst_dir: &Path, cut: bool, policy: Conflict, shared: &Mutex<Progress>, cancel: &AtomicBool) {
    let ctx = Ctx { shared, cancel };
    {
        let mut p = shared.lock().unwrap();
        p.total_items = srcs.len();
    }
    let total_bytes: u64 = srcs.iter().map(|s| tree_size(s)).sum();
    shared.lock().unwrap().total_bytes = total_bytes;

    for src in srcs {
        if ctx.cancelled() {
            shared.lock().unwrap().cancelled = true;
            return;
        }
        let Some(name) = src.file_name() else { continue };
        let label = name.to_string_lossy().into_owned();
        shared.lock().unwrap().current = label.clone();

        if cut && src.parent() == Some(dst_dir) {
            shared.lock().unwrap().done_items += 1; // moving into the same folder is a no-op
            continue;
        }
        let wanted = dst_dir.join(name);
        let dst = if !wanted.exists() || src.parent() == Some(dst_dir) {
            unique_path(dst_dir, name)
        } else {
            match policy {
                Conflict::KeepBoth => unique_path(dst_dir, name),
                Conflict::Skip => {
                    shared.lock().unwrap().done_items += 1;
                    continue;
                }
                Conflict::Replace => {
                    if let Err(e) = guard::trash(vec![wanted.clone()]) {
                        shared.lock().unwrap().errors.push(format!("{label}: cannot replace: {e}"));
                        continue;
                    }
                    wanted
                }
            }
        };
        let result: io::Result<bool> = if dst.starts_with(src) {
            Err(io::Error::other("cannot paste a folder into itself"))
        } else if cut {
            match guard::rename(src, &dst) {
                Ok(()) => {
                    ctx.add_bytes(tree_size(&dst));
                    Ok(true)
                }
                // rename fails across volumes: copy, then remove the original
                Err(_) => copy_tree(src, &dst, &ctx).and_then(|done| {
                    if done {
                        remove_any(src)?;
                    }
                    Ok(done)
                }),
            }
        } else {
            copy_tree(src, &dst, &ctx)
        };
        let mut p = shared.lock().unwrap();
        match result {
            Ok(true) => {
                p.done_items += 1;
                p.results.push(Done { src: src.clone(), dst });
            }
            Ok(false) => {
                drop(p);
                let _ = remove_any(&dst); // a half-copied folder tree
                shared.lock().unwrap().cancelled = true;
                return;
            }
            Err(e) => {
                p.errors.push(format!("{label}: {e}"));
                drop(p);
                if !cut {
                    let _ = remove_any(&dst); // don't leave a failed copy behind
                }
            }
        }
    }
}

pub(crate) fn run_trash(paths: &[PathBuf], shared: &Mutex<Progress>, cancel: &AtomicBool) {
    shared.lock().unwrap().total_items = paths.len();
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            shared.lock().unwrap().cancelled = true;
            return;
        }
        let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        shared.lock().unwrap().current = label.clone();
        let result = guard::trash(vec![path.clone()]);
        let mut p = shared.lock().unwrap();
        match result {
            Ok(()) => {
                p.done_items += 1;
                p.results.push(Done { src: path.clone(), dst: path.clone() });
            }
            Err(e) => p.errors.push(format!("{label}: {e}")),
        }
    }
}

pub(crate) fn run_purge(paths: &[PathBuf], shared: &Mutex<Progress>, cancel: &AtomicBool) {
    shared.lock().unwrap().total_items = paths.len();
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            shared.lock().unwrap().cancelled = true;
            return;
        }
        let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        shared.lock().unwrap().current = label.clone();
        let result = remove_any(path);
        let mut p = shared.lock().unwrap();
        match result {
            Ok(()) => {
                p.done_items += 1;
                p.results.push(Done { src: path.clone(), dst: path.clone() });
            }
            Err(e) => p.errors.push(format!("{label}: {e}")),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Undo
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoOp {
    /// `from` was renamed/moved to `to`; undo moves it back.
    Rename { from: PathBuf, to: PathBuf },
    /// `path` was created (a copy or a new folder); undo sends it to the recycle bin.
    Created { path: PathBuf },
    /// `path` was sent to the recycle bin; undo restores it.
    Trashed { path: PathBuf },
}

#[derive(Clone, Debug)]
pub struct UndoBatch {
    pub label: String,
    pub ops: Vec<UndoOp>,
}

#[derive(Default)]
pub struct UndoStack {
    stack: Vec<UndoBatch>,
}

impl gpui::Global for UndoStack {}

const UNDO_LIMIT: usize = 50;

impl UndoStack {
    pub fn push(&mut self, batch: UndoBatch) {
        if batch.ops.is_empty() {
            return;
        }
        self.stack.push(batch);
        if self.stack.len() > UNDO_LIMIT {
            self.stack.remove(0);
        }
    }
    pub fn pop(&mut self) -> Option<UndoBatch> {
        self.stack.pop()
    }
    #[cfg(test)]
    pub fn peek(&self) -> Option<&UndoBatch> {
        self.stack.last()
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.stack.len()
    }
}

/// Build the undo batch for a finished job.
pub fn batch_for(kind: JobKind, results: &[Done]) -> UndoBatch {
    let n = results.len();
    let (label, ops) = match kind {
        JobKind::Copy => (
            format!("copy {n} item(s)"),
            results.iter().map(|d| UndoOp::Created { path: d.dst.clone() }).collect(),
        ),
        JobKind::Move => (
            format!("move {n} item(s)"),
            results.iter().map(|d| UndoOp::Rename { from: d.src.clone(), to: d.dst.clone() }).collect(),
        ),
        JobKind::Trash => (
            format!("delete {n} item(s)"),
            results.iter().map(|d| UndoOp::Trashed { path: d.src.clone() }).collect(),
        ),
        JobKind::Purge => (format!("permanently delete {n} item(s)"), Vec::new()), // cannot be undone
    };
    UndoBatch { label, ops }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn restore_from_trash(path: &Path) -> Result<(), String> {
    guard::check(path).map_err(|e| e.to_string())?;
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    let items = trash::os_limited::list().map_err(|e| e.to_string())?;
    let newest = items
        .into_iter()
        .filter(|i| same_path(&i.original_path(), path))
        .max_by_key(|i| i.time_deleted)
        .ok_or_else(|| format!("{} is not in the recycle bin any more", path.display()))?;
    trash::os_limited::restore_all([newest]).map_err(|e| e.to_string())
}

/// Revert one batch (operations in reverse order). Returns how many steps succeeded, or the
/// collected error messages if any step failed (the rest are still attempted).
pub fn undo(batch: &UndoBatch) -> Result<usize, Vec<String>> {
    let (mut ok, mut errors) = (0, Vec::new());
    for op in batch.ops.iter().rev() {
        let result: Result<(), String> = match op {
            UndoOp::Rename { from, to } => {
                if from.exists() {
                    Err(format!("{} already exists", from.display()))
                } else {
                    guard::rename(to, from).map_err(|e| format!("{}: {e}", to.display()))
                }
            }
            UndoOp::Created { path } => {
                if path.exists() { guard::trash(vec![path.clone()]) } else { Ok(()) }
            }
            UndoOp::Trashed { path } => restore_from_trash(path),
        };
        match result {
            Ok(()) => ok += 1,
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() { Ok(ok) } else { Err(errors) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory inside the shared test sandbox.
    fn fixture(name: &str) -> PathBuf {
        let d = guard::test_root().join(format!("ops-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn write(p: &Path, text: &str) {
        fs::write(p, text).unwrap();
    }
    fn run(srcs: &[PathBuf], dst: &Path, cut: bool) -> Progress {
        let shared = Mutex::new(Progress::default());
        run_transfer(srcs, dst, cut, Conflict::KeepBoth, &shared, &AtomicBool::new(false));
        shared.into_inner().unwrap()
    }

    fn run_with(srcs: &[PathBuf], dst: &Path, policy: Conflict) -> Progress {
        let shared = Mutex::new(Progress::default());
        run_transfer(srcs, dst, false, policy, &shared, &AtomicBool::new(false));
        shared.into_inner().unwrap()
    }

    #[test]
    fn conflict_policies() {
        let d = fixture("conflict");
        let (src, dst) = (d.join("src"), d.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        write(&src.join("a.txt"), "new");
        write(&dst.join("a.txt"), "old");
        let srcs = [src.join("a.txt")];
        assert_eq!(conflicts(&srcs, &dst, false), srcs.to_vec());
        assert!(conflicts(&srcs, &src, false).is_empty()); // same folder: never a prompt

        let p = run_with(&srcs, &dst, Conflict::Skip);
        assert_eq!(p.done_items, 1);
        assert!(p.results.is_empty());
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");

        run_with(&srcs, &dst, Conflict::KeepBoth);
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dst.join("a (copy).txt")).unwrap(), "new");

        let p = run_with(&srcs, &dst, Conflict::Replace);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "new");
    }

    #[test]
    fn unique_path_numbers_copies() {
        let d = fixture("unique");
        write(&d.join("a.txt"), "x");
        assert_eq!(unique_path(&d, OsStr::new("b.txt")), d.join("b.txt"));
        assert_eq!(unique_path(&d, OsStr::new("a.txt")), d.join("a (copy).txt"));
        write(&d.join("a (copy).txt"), "x");
        assert_eq!(unique_path(&d, OsStr::new("a.txt")), d.join("a (copy 2).txt"));
    }

    #[test]
    fn copy_file_and_tree_reports_progress() {
        let d = fixture("copy");
        let (src, dst) = (d.join("src"), d.join("dst"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&dst).unwrap();
        write(&src.join("a.txt"), "hello");
        write(&src.join("sub").join("b.txt"), "world!!");
        let p = run(&[src.join("a.txt"), src.join("sub")], &dst, false);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert_eq!((p.total_items, p.done_items), (2, 2));
        assert_eq!((p.total_bytes, p.done_bytes), (12, 12));
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "hello");
        assert_eq!(fs::read_to_string(dst.join("sub").join("b.txt")).unwrap(), "world!!");
        assert!(src.join("a.txt").exists(), "copy must keep the original");
        assert_eq!(p.results.len(), 2);
        assert!((p.fraction() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn copying_twice_gets_a_new_name_instead_of_overwriting() {
        let d = fixture("twice");
        write(&d.join("a.txt"), "1");
        let other = d.join("other");
        fs::create_dir_all(&other).unwrap();
        write(&other.join("a.txt"), "ORIGINAL");
        let p = run(&[d.join("a.txt")], &other, false);
        assert_eq!(fs::read_to_string(other.join("a.txt")).unwrap(), "ORIGINAL");
        assert_eq!(p.results[0].dst, other.join("a (copy).txt"));
    }

    #[test]
    fn move_removes_the_source_and_records_the_pair() {
        let d = fixture("move");
        let dst = d.join("dst");
        fs::create_dir_all(&dst).unwrap();
        write(&d.join("a.txt"), "m");
        let p = run(&[d.join("a.txt")], &dst, true);
        assert!(!d.join("a.txt").exists());
        assert_eq!(fs::read_to_string(dst.join("a.txt")).unwrap(), "m");
        assert_eq!(p.results, vec![Done { src: d.join("a.txt"), dst: dst.join("a.txt") }]);
    }

    #[test]
    fn moving_into_the_same_folder_is_a_noop() {
        let d = fixture("samedir");
        write(&d.join("a.txt"), "m");
        let p = run(&[d.join("a.txt")], &d, true);
        assert!(d.join("a.txt").exists());
        assert!(p.results.is_empty() && p.errors.is_empty());
        assert_eq!(p.done_items, 1);
    }

    #[test]
    fn folder_into_itself_is_refused() {
        let d = fixture("itself");
        let f = d.join("f");
        fs::create_dir_all(&f).unwrap();
        let p = run(&[f.clone()], &f, false);
        assert_eq!(p.errors.len(), 1, "{:?}", p.errors);
        assert!(p.results.is_empty());
    }

    #[test]
    fn cancel_before_start_does_nothing() {
        let d = fixture("cancel");
        let dst = d.join("dst");
        fs::create_dir_all(&dst).unwrap();
        write(&d.join("a.txt"), "x");
        let shared = Mutex::new(Progress::default());
        run_transfer(&[d.join("a.txt")], &dst, false, Conflict::KeepBoth, &shared, &AtomicBool::new(true));
        let p = shared.into_inner().unwrap();
        assert!(p.cancelled);
        assert!(!dst.join("a.txt").exists());
    }

    #[test]
    fn cancel_mid_file_removes_the_partial_copy() {
        let d = fixture("cancelmid");
        let big = d.join("big.bin");
        fs::write(&big, vec![7u8; 3 << 20]).unwrap(); // 3 chunks
        let dst = d.join("out.bin");
        let mut chunks = 0;
        let done = guard::copy_chunked(&big, &dst, &mut |_| {
            chunks += 1;
            chunks < 2 // cancel after the second chunk
        })
        .unwrap();
        assert!(!done);
        assert!(!dst.exists(), "partial file must be removed");
    }

    #[test]
    fn job_runs_on_a_worker_thread_and_finishes() {
        let d = fixture("job");
        let dst = d.join("dst");
        fs::create_dir_all(&dst).unwrap();
        write(&d.join("a.txt"), "job");
        let job = spawn_transfer(vec![d.join("a.txt")], dst.clone(), false, Conflict::KeepBoth);
        let start = std::time::Instant::now();
        while !job.is_finished() {
            assert!(start.elapsed().as_secs() < 10, "job never finished");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let p = job.snapshot();
        assert_eq!(p.done_items, 1);
        assert!(dst.join("a.txt").exists());
    }

    #[test]
    fn purge_deletes_files_and_folders_for_good() {
        let d = fixture("purge");
        fs::create_dir_all(d.join("dir").join("inner")).unwrap();
        write(&d.join("dir").join("inner").join("f.txt"), "x");
        write(&d.join("a.txt"), "x");
        let shared = Mutex::new(Progress::default());
        run_purge(&[d.join("dir"), d.join("a.txt")], &shared, &AtomicBool::new(false));
        let p = shared.into_inner().unwrap();
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        assert!(!d.join("dir").exists() && !d.join("a.txt").exists());
        assert!(batch_for(JobKind::Purge, &p.results).ops.is_empty(), "purge is not undoable");
    }

    #[test]
    fn undo_move_puts_the_file_back() {
        let d = fixture("undomove");
        let dst = d.join("dst");
        fs::create_dir_all(&dst).unwrap();
        write(&d.join("a.txt"), "m");
        let p = run(&[d.join("a.txt")], &dst, true);
        let batch = batch_for(JobKind::Move, &p.results);
        assert_eq!(undo(&batch), Ok(1));
        assert!(d.join("a.txt").exists());
        assert!(!dst.join("a.txt").exists());
    }

    #[test]
    fn undo_rename_refuses_to_overwrite() {
        let d = fixture("undorename");
        write(&d.join("new.txt"), "n");
        write(&d.join("old.txt"), "blocker");
        let batch = UndoBatch {
            label: "rename".into(),
            ops: vec![UndoOp::Rename { from: d.join("old.txt"), to: d.join("new.txt") }],
        };
        assert!(undo(&batch).is_err());
        assert_eq!(fs::read_to_string(d.join("old.txt")).unwrap(), "blocker");
        assert!(d.join("new.txt").exists());
    }

    #[test]
    fn undo_batch_is_applied_in_reverse() {
        let d = fixture("undoorder");
        write(&d.join("a"), "1");
        // a -> b -> c recorded in that order; undo must go c -> b -> a
        fs::rename(d.join("a"), d.join("b")).unwrap();
        fs::rename(d.join("b"), d.join("c")).unwrap();
        let batch = UndoBatch {
            label: "two renames".into(),
            ops: vec![
                UndoOp::Rename { from: d.join("a"), to: d.join("b") },
                UndoOp::Rename { from: d.join("b"), to: d.join("c") },
            ],
        };
        assert_eq!(undo(&batch), Ok(2));
        assert!(d.join("a").exists() && !d.join("b").exists() && !d.join("c").exists());
    }

    #[test]
    fn stack_is_lifo_capped_and_skips_empty_batches() {
        let mut s = UndoStack::default();
        s.push(UndoBatch { label: "empty".into(), ops: vec![] });
        assert_eq!(s.len(), 0);
        for i in 0..60 {
            s.push(UndoBatch { label: i.to_string(), ops: vec![UndoOp::Created { path: "x".into() }] });
        }
        assert_eq!(s.len(), UNDO_LIMIT);
        assert_eq!(s.peek().unwrap().label, "59");
        assert_eq!(s.pop().unwrap().label, "59");
    }
}
