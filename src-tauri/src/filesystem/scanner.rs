//! Streaming, cancellable directory scan. Symlinks are not followed by default;
//! when following is enabled, walkdir's loop detection reports cycles as errors.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use super::mover::is_temp_file;
use super::paths::PACKAGE_DIR_SUFFIXES;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanOptions {
    pub recursive: bool,
    pub include_hidden: bool,
    pub follow_symlinks: bool,
    /// Exact names (case-insensitive) of files or folders to skip.
    pub excluded_names: Vec<String>,
    /// Name suffixes to skip, such as `.tmp` or `~`.
    pub excluded_suffixes: Vec<String>,
    /// Name prefixes to skip, such as `~$` (Office lock files).
    pub excluded_prefixes: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_hidden: false,
            follow_symlinks: false,
            excluded_names: [
                ".DS_Store", "Thumbs.db", "desktop.ini", ".localized", ".Spotlight-V100", ".Trashes",
                ".fseventsd", ".TemporaryItems", "$RECYCLE.BIN", "System Volume Information",
                "node_modules", ".git", ".svn", ".hg", "__pycache__", ".cache", ".venv", "venv",
                ".idea", ".vscode", "target", ".gradle", "Pods", "DerivedData", ".thumbnails",
                ".filesorter-replaced",
            ]
            .map(String::from)
            .to_vec(),
            excluded_suffixes: [".tmp", ".temp", ".part", ".crdownload", ".download", ".partial", "~", ".swp", ".lock"]
                .map(String::from)
                .to_vec(),
            excluded_prefixes: ["~$", ".~lock."].map(String::from).to_vec(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedFile {
    pub path: PathBuf,
    pub size: u64,
    /// Seconds since the Unix epoch, if the platform reports it.
    pub modified: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct ScanOutput {
    pub files: Vec<ScannedFile>,
    pub issues: Vec<ScanIssue>,
    pub skipped: u64,
    pub cancelled: bool,
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

fn excluded(name: &str, opts: &ScanOptions) -> bool {
    let lower = name.to_lowercase();
    opts.excluded_names.iter().any(|n| n.to_lowercase() == lower)
        || opts.excluded_suffixes.iter().any(|s| lower.ends_with(&s.to_lowercase()))
        || opts.excluded_prefixes.iter().any(|p| lower.starts_with(&p.to_lowercase()))
}

/// Walks `root`, calling `on_batch(files_so_far)` every `batch` files so the UI
/// can show progress. `skip_dirs` are folders never entered (e.g. category
/// folders already produced, when they are not meant to be re-sorted).
pub fn scan(
    root: &Path,
    opts: &ScanOptions,
    cancel: &AtomicBool,
    batch: usize,
    mut on_batch: impl FnMut(u64),
) -> ScanOutput {
    let mut out = ScanOutput::default();
    let walker = WalkDir::new(root)
        .follow_links(opts.follow_symlinks)
        .max_depth(if opts.recursive { usize::MAX } else { 1 })
        .min_depth(1);
    let mut it = walker.into_iter();
    loop {
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            break;
        }
        let Some(entry) = it.next() else { break };
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                let path = e.path().map(|p| rel(root, p)).unwrap_or_default();
                let message = if e.loop_ancestor().is_some() {
                    "symlink loop detected; skipped".to_string()
                } else if let Some(io) = e.io_error() {
                    super::mover::describe_io(io)
                } else {
                    e.to_string()
                };
                out.issues.push(ScanIssue { path, message });
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy();
        let ft = entry.file_type();
        let skip = (!opts.include_hidden && is_hidden(&name)) || excluded(&name, opts);
        if ft.is_dir() {
            let lower = name.to_lowercase();
            if skip || PACKAGE_DIR_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
                out.skipped += 1;
                it.skip_current_dir();
            }
            continue;
        }
        if ft.is_symlink() {
            // Only reached when not following links.
            out.skipped += 1;
            continue;
        }
        if !ft.is_file() || skip || is_temp_file(entry.path()) {
            out.skipped += 1;
            continue;
        }
        match entry.metadata() {
            Ok(m) => {
                let modified = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64);
                out.files.push(ScannedFile { path: entry.into_path(), size: m.len(), modified });
                if out.files.len() % batch == 0 {
                    on_batch(out.files.len() as u64);
                }
            }
            Err(e) => out.issues.push(ScanIssue {
                path: rel(root, entry.path()),
                message: e.to_string(),
            }),
        }
    }
    on_batch(out.files.len() as u64);
    out
}

/// Path relative to the scan root, for logs and messages.
pub fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(out: &ScanOutput, root: &Path) -> Vec<String> {
        let mut v: Vec<_> = out.files.iter().map(|f| rel(root, &f.path).replace('\\', "/")).collect();
        v.sort();
        v
    }

    #[test]
    fn respects_hidden_recursive_and_exclusions() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a.pdf"), b"1").unwrap();
        fs::write(r.join(".hidden.txt"), b"1").unwrap();
        fs::write(r.join(".DS_Store"), b"1").unwrap();
        fs::write(r.join("dl.crdownload"), b"1").unwrap();
        fs::write(r.join("~$lock.docx"), b"1").unwrap();
        fs::create_dir_all(r.join("sub/node_modules")).unwrap();
        fs::write(r.join("sub/b.png"), b"1").unwrap();
        fs::write(r.join("sub/node_modules/c.js"), b"1").unwrap();
        fs::create_dir_all(r.join("Thing.app/Contents")).unwrap();
        fs::write(r.join("Thing.app/Contents/x.txt"), b"1").unwrap();

        let cancel = AtomicBool::new(false);
        let out = scan(r, &ScanOptions::default(), &cancel, 100, |_| {});
        assert_eq!(names(&out, r), vec!["a.pdf", "sub/b.png"]);

        let opts = ScanOptions { recursive: false, include_hidden: true, ..Default::default() };
        let out = scan(r, &opts, &cancel, 100, |_| {});
        assert_eq!(names(&out, r), vec![".hidden.txt", "a.pdf"]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped_and_loops_detected() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir(r.join("dir")).unwrap();
        fs::write(r.join("dir/real.txt"), b"1").unwrap();
        std::os::unix::fs::symlink(r.join("dir/real.txt"), r.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(r, r.join("dir/loop")).unwrap();
        let cancel = AtomicBool::new(false);
        let out = scan(r, &ScanOptions::default(), &cancel, 100, |_| {});
        assert_eq!(names(&out, r), vec!["dir/real.txt"]);

        let opts = ScanOptions { follow_symlinks: true, ..Default::default() };
        let out = scan(r, &opts, &cancel, 100, |_| {});
        assert!(out.issues.iter().any(|i| i.message.contains("loop")), "{:?}", out.issues);
    }

    #[test]
    fn cancel_stops_scan() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..10 {
            fs::write(d.path().join(format!("{i}.txt")), b"1").unwrap();
        }
        let cancel = AtomicBool::new(true);
        let out = scan(d.path(), &ScanOptions::default(), &cancel, 1, |_| {});
        assert!(out.cancelled);
        assert!(out.files.is_empty());
    }
}
