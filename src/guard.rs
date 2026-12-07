//! Sandbox guard for UI tests.
//!
//! Started with `--sandbox <dir>`, the app refuses to navigate to, read-modify or
//! otherwise touch anything outside `<dir>`: every filesystem mutation in the app goes
//! through the wrappers below, which check the (symlink-resolved) path first. In sandbox
//! mode opening files, bookmarks and the saved session are disabled as well, so a test
//! cannot launch other programs or change the user's real settings.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

static SANDBOX: OnceLock<PathBuf> = OnceLock::new();

/// Enter sandbox mode. `root` must be an existing directory; it is stored canonicalized.
pub fn enable(root: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::other("sandbox root is not a directory"));
    }
    SANDBOX.set(root).map_err(|_| io::Error::other("sandbox already enabled"))
}

pub fn root() -> Option<&'static Path> {
    SANDBOX.get().map(PathBuf::as_path)
}

pub fn active() -> bool {
    SANDBOX.get().is_some()
}

/// Resolve symlinks and `..` as far as the filesystem allows. Paths that don't exist yet
/// are resolved through their parent; an unresolvable `..` yields an empty path, which
/// never lies inside the sandbox.
fn resolve(path: &Path) -> PathBuf {
    let path = if path.is_relative() {
        std::env::current_dir().unwrap_or_default().join(path)
    } else {
        path.to_path_buf()
    };
    if let Ok(p) = path.canonicalize() {
        return p;
    }
    if path.components().any(|c| c == Component::ParentDir) {
        return PathBuf::new();
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolve(parent).join(name),
        _ => PathBuf::new(),
    }
}

/// `Ok` if `path` may be touched: always outside sandbox mode, otherwise only inside the root.
pub fn check(path: &Path) -> io::Result<()> {
    let Some(root) = SANDBOX.get() else { return Ok(()) };
    if resolve(path).starts_with(root) {
        Ok(())
    } else {
        Err(io::Error::other(format!("{} is outside the sandbox", path.display())))
    }
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    check(from)?;
    check(to)?;
    std::fs::rename(from, to)
}

pub fn create_dir(path: &Path) -> io::Result<()> {
    check(path)?;
    std::fs::create_dir(path)
}

/// Copy in 1 MiB chunks, reporting each chunk's size to `on_chunk`; returning `false` from it
/// cancels (the partial destination is removed and `Ok(false)` is returned). Never overwrites.
pub fn copy_chunked(from: &Path, to: &Path, on_chunk: &mut dyn FnMut(u64) -> bool) -> io::Result<bool> {
    use std::io::{Read, Write};
    check(from)?;
    check(to)?;
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        if !on_chunk(n as u64) {
            drop(dst);
            let _ = std::fs::remove_file(to);
            return Ok(false);
        }
    }
    if let Ok(modified) = src.metadata().and_then(|m| m.modified()) {
        let _ = dst.set_modified(modified);
    }
    Ok(true)
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    check(path)?;
    std::fs::remove_file(path)
}

pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    check(path)?;
    std::fs::remove_dir_all(path)
}

pub fn trash(paths: Vec<PathBuf>) -> Result<(), String> {
    for p in &paths {
        check(p).map_err(|e| e.to_string())?;
    }
    trash::delete_all(paths).map_err(|e| e.to_string())
}

/// Open with the OS default application. Disabled entirely in sandbox mode.
pub fn open(path: &Path) -> io::Result<()> {
    if active() {
        return Err(io::Error::other("opening files is disabled in the sandbox"));
    }
    open::that_detached(path)
}

/// A sandbox root shared by every unit test in the process (the guard is a process-wide static),
/// so tests that mutate files can run through the real guard.
#[cfg(test)]
pub(crate) fn test_root() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::temp_dir().join(format!("gpui-files-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        enable(&d).unwrap();
        d.canonicalize().unwrap()
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        let r = test_root();
        std::fs::create_dir_all(r.join("inner")).unwrap();
        r
    }

    #[test]
    fn allows_paths_inside() {
        let r = &root();
        assert!(check(r).is_ok());
        assert!(check(&r.join("inner")).is_ok());
        assert!(check(&r.join("not-yet-created.txt")).is_ok());
        assert!(check(&r.join("a/b/c/not-yet")).is_ok());
    }

    #[test]
    fn rejects_paths_outside() {
        let r = &root();
        assert!(check(r.parent().unwrap()).is_err());
        assert!(check(&std::env::temp_dir()).is_err());
        assert!(check(Path::new(r"C:\Windows")).is_err() || cfg!(not(windows)));
    }

    #[test]
    fn rejects_dotdot_escapes() {
        let r = &root();
        assert!(check(&r.join("inner").join("..").join("..")).is_err());
        assert!(check(&r.join("missing").join("..").join("..").join("x")).is_err());
    }

    #[test]
    fn sibling_with_same_prefix_is_outside() {
        let r = &root();
        let sibling = PathBuf::from(format!("{}-evil", r.display()));
        assert!(check(&sibling).is_err());
    }

    #[test]
    fn mutations_are_blocked_outside_and_work_inside() {
        let r = &root();
        let outside = r.parent().unwrap().join("gpui-files-should-never-exist");
        assert!(create_dir(&outside).is_err());
        assert!(!outside.exists());
        assert!(rename(&r.join("inner"), &outside).is_err());
        assert!(remove_dir_all(&outside).is_err());
        assert!(trash(vec![outside]).is_err());
        let ok = r.join("made-by-test");
        assert!(create_dir(&ok).is_ok());
        assert!(remove_dir_all(&ok).is_ok());
    }

    #[test]
    fn open_is_disabled() {
        root();
        assert!(open(Path::new("anything")).is_err());
    }
}
