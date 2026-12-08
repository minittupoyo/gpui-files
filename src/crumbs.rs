//! Breadcrumb segments for the address bar.

use std::path::{Component, Path, PathBuf};

/// (label, full path of that segment) for each part of `dir`.
pub fn breadcrumbs(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut acc = PathBuf::new();
    let mut out = Vec::new();
    for c in dir.components() {
        acc.push(c.as_os_str());
        match c {
            Component::RootDir => {}
            Component::Prefix(_) => {
                let text = c.as_os_str().to_string_lossy().into_owned();
                let label = text.strip_prefix(r"\\?\").unwrap_or(&text).to_string();
                // "C:" alone means "current folder on C:", so point at the drive root.
                out.push((label, PathBuf::from(format!("{}\\", acc.display()))));
            }
            _ => out.push((c.as_os_str().to_string_lossy().into_owned(), acc.clone())),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_windows_path_into_clickable_segments() {
        let b = breadcrumbs(Path::new(r"C:\Users\alice\Videos"));
        let labels: Vec<_> = b.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["C:", "Users", "alice", "Videos"]);
        assert_eq!(b[0].1, PathBuf::from(r"C:\"));
        assert_eq!(b[2].1, PathBuf::from(r"C:\Users\alice"));
    }

    #[test]
    fn verbatim_prefix_is_hidden_in_labels() {
        let b = breadcrumbs(Path::new(r"\\?\C:\Temp"));
        assert_eq!(b[0].0, "C:");
        assert_eq!(b[1].0, "Temp");
    }
}
