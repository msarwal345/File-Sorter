//! Moving a single file without ever overwriting anything.
//!
//! Strategy:
//! 1. `hard_link(src, dest)` - atomic, fails if `dest` exists, works on the same
//!    volume and keeps every bit of metadata (it is the same inode). Then unlink `src`.
//! 2. If the filesystem cannot hard-link (other volume, FAT/exFAT, some network
//!    shares, Android shared storage): copy into a temp file next to `dest`,
//!    verify size + checksum, restore timestamps and permissions, publish the temp
//!    under its final name without overwriting, and only then remove `src`.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::hash::Hasher;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const TEMP_MARKER: &str = ".filesorter-tmp";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveMethod {
    /// Same volume; the file itself never changed, so all metadata is intact.
    Link,
    /// Same volume without hard-link support (e.g. Android shared storage, exFAT):
    /// checked rename. Metadata is intact.
    Rename,
    /// Copied and verified; timestamps/permissions restored where `metadata_preserved` says.
    Copy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveOutcome {
    pub method: MoveMethod,
    pub metadata_preserved: bool,
}

#[derive(Debug)]
pub enum MoveError {
    /// Destination appeared before we could claim it. Caller picks a new name.
    DestinationExists,
    Io(io::Error),
    Verify(String),
}

impl std::fmt::Display for MoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MoveError::DestinationExists => write!(f, "a file with that name already exists"),
            MoveError::Io(e) => write!(f, "{}", describe_io(e)),
            MoveError::Verify(m) => write!(f, "copy verification failed: {m}"),
        }
    }
}

pub fn describe_io(e: &io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => "permission denied (the file may be locked or read-only)".into(),
        ErrorKind::NotFound => "file no longer exists at its original location".into(),
        ErrorKind::StorageFull => "the destination disk is full".into(),
        ErrorKind::InvalidFilename => "the name is not valid on this disk".into(),
        ErrorKind::ReadOnlyFilesystem => "the disk is read-only".into(),
        ErrorKind::ResourceBusy => "the file is in use by another app".into(),
        _ => e.to_string(),
    }
}

/// True if something (file, dir or dangling symlink) occupies `p`.
pub fn occupied(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// `report.pdf` -> `report (1).pdf`, `report (2).pdf`, ... Skips names that are
/// on disk or already reserved in this run (compared case-insensitively, so it is
/// also correct on case-insensitive filesystems).
pub fn unique_name(dir: &Path, file_name: &str, reserved: &HashSet<String>) -> PathBuf {
    let candidate = dir.join(file_name);
    if !occupied(&candidate) && !reserved.contains(&key(&candidate)) {
        return candidate;
    }
    let (stem, ext) = split_name(file_name);
    for n in 1..u32::MAX {
        let name = format!("{stem} ({n}){ext}");
        let c = dir.join(&name);
        if !occupied(&c) && !reserved.contains(&key(&c)) {
            return c;
        }
    }
    unreachable!("ran out of suffixes")
}

/// Case-insensitive identity used for conflict detection.
pub fn key(p: &Path) -> String {
    let s = p.to_string_lossy().to_lowercase();
    // Windows accepts both separators; compare them as one.
    if cfg!(windows) { s.replace('/', "\\") } else { s }
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Moves `src` to `dest`. Never replaces an existing `dest`.
pub fn move_no_overwrite(src: &Path, dest: &Path) -> Result<MoveOutcome, MoveError> {
    if occupied(dest) {
        return Err(MoveError::DestinationExists);
    }
    match fs::hard_link(src, dest) {
        Ok(()) => {
            if let Err(e) = fs::remove_file(src) {
                // Undo the link so the file is not left in two places.
                let _ = fs::remove_file(dest);
                return Err(MoveError::Io(e));
            }
            return Ok(MoveOutcome { method: MoveMethod::Link, metadata_preserved: true });
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(MoveError::DestinationExists),
        Err(e) if e.kind() == ErrorKind::NotFound || e.kind() == ErrorKind::PermissionDenied => {
            // Could be a missing source or an unlinkable FS; let copy decide.
            if !src.exists() {
                return Err(MoveError::Io(e));
            }
        }
        Err(_) => {}
    }
    if same_volume(src, dest) {
        // No hard links here, but a rename stays on this disk and keeps metadata.
        // Check-then-rename has a narrow race (documented in the README).
        if occupied(dest) {
            return Err(MoveError::DestinationExists);
        }
        return match fs::rename(src, dest) {
            Ok(()) => Ok(MoveOutcome { method: MoveMethod::Rename, metadata_preserved: true }),
            Err(_) => copy_then_remove(src, dest),
        };
    }
    copy_then_remove(src, dest)
}

#[cfg(unix)]
fn same_volume(src: &Path, dest: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(src), dest.parent().map(fs::metadata)) {
        (Ok(a), Some(Ok(b))) => a.dev() == b.dev(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_volume(_src: &Path, _dest: &Path) -> bool {
    // NTFS supports hard links; other Windows filesystems take the verified copy path.
    false
}

fn temp_path_for(dest: &Path) -> PathBuf {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    dest.with_file_name(format!(".{name}.{nonce}{TEMP_MARKER}"))
}

pub fn is_temp_file(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(TEMP_MARKER))
}

fn copy_then_remove(src: &Path, dest: &Path) -> Result<MoveOutcome, MoveError> {
    let meta = fs::metadata(src).map_err(MoveError::Io)?;
    let tmp = temp_path_for(dest);
    let result = (|| {
        let src_hash = copy_hashing(src, &tmp)?;
        let tmp_meta = fs::metadata(&tmp).map_err(MoveError::Io)?;
        if tmp_meta.len() != meta.len() {
            return Err(MoveError::Verify(format!(
                "expected {} bytes, wrote {}",
                meta.len(),
                tmp_meta.len()
            )));
        }
        if hash_file(&tmp).map_err(MoveError::Io)? != src_hash {
            return Err(MoveError::Verify("contents differ after copy".into()));
        }
        let mut preserved = true;
        if fs::set_permissions(&tmp, meta.permissions()).is_err() {
            preserved = false;
        }
        if restore_times(&tmp, &meta).is_err() {
            preserved = false;
        }
        publish(&tmp, dest)?;
        Ok(preserved)
    })();
    let preserved = match result {
        Ok(p) => p,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if let Err(e) = fs::remove_file(src) {
        // The verified copy is in place; keep the original too rather than lose data.
        return Err(MoveError::Io(io::Error::new(
            e.kind(),
            format!(
                "copied to the new folder, but the original could not be removed ({}); both copies were kept",
                describe_io(&e)
            ),
        )));
    }
    Ok(MoveOutcome { method: MoveMethod::Copy, metadata_preserved: preserved })
}

/// Renames the verified temp file to `dest` without overwriting.
fn publish(tmp: &Path, dest: &Path) -> Result<(), MoveError> {
    match fs::hard_link(tmp, dest) {
        Ok(()) => {
            let _ = fs::remove_file(tmp);
            Ok(())
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(MoveError::DestinationExists),
        Err(_) => {
            // Filesystems without hard links: check-then-rename. A narrow race
            // remains here and is documented in the README.
            if occupied(dest) {
                return Err(MoveError::DestinationExists);
            }
            fs::rename(tmp, dest).map_err(MoveError::Io)
        }
    }
}

fn restore_times(p: &Path, meta: &fs::Metadata) -> io::Result<()> {
    let mut times = fs::FileTimes::new().set_modified(meta.modified()?);
    if let Ok(a) = meta.accessed() {
        times = times.set_accessed(a);
    }
    OpenOptions::new().write(true).open(p)?.set_times(times)
}

/// Modification time in whole seconds since the Unix epoch.
pub fn mtime_secs(p: &Path) -> Option<i64> {
    let t = fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64)
}

#[cfg(test)]
pub fn set_mtime(p: &Path, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    OpenOptions::new().write(true).open(p).unwrap().set_times(fs::FileTimes::new().set_modified(t)).unwrap();
}

fn copy_hashing(src: &Path, tmp: &Path) -> Result<u64, MoveError> {
    let mut input = File::open(src).map_err(MoveError::Io)?;
    let mut out = OpenOptions::new().write(true).create_new(true).open(tmp).map_err(MoveError::Io)?;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = input.read(&mut buf).map_err(MoveError::Io)?;
        if n == 0 {
            break;
        }
        hasher.write(&buf[..n]);
        out.write_all(&buf[..n]).map_err(MoveError::Io)?;
    }
    out.sync_all().map_err(MoveError::Io)?;
    Ok(hasher.finish())
}

fn hash_file(p: &Path) -> io::Result<u64> {
    let mut f = File::open(p)?;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hasher.finish());
        }
        hasher.write(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_name_appends_suffix() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("report.pdf"), b"x").unwrap();
        fs::write(d.path().join("report (1).pdf"), b"x").unwrap();
        let mut reserved = HashSet::new();
        reserved.insert(key(&d.path().join("REPORT (2).PDF")));
        let got = unique_name(d.path(), "report.pdf", &reserved);
        assert_eq!(got.file_name().unwrap(), "report (3).pdf");
        assert_eq!(unique_name(d.path(), "notes", &HashSet::new()).file_name().unwrap(), "notes");
        fs::write(d.path().join("notes"), b"x").unwrap();
        assert_eq!(unique_name(d.path(), "notes", &HashSet::new()).file_name().unwrap(), "notes (1)");
    }

    #[test]
    fn move_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.txt");
        let dest = d.path().join("b.txt");
        fs::write(&src, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();
        assert!(matches!(move_no_overwrite(&src, &dest), Err(MoveError::DestinationExists)));
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert_eq!(fs::read(&src).unwrap(), b"new");
    }

    #[test]
    fn move_same_volume_preserves_contents_and_mtime() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.bin");
        fs::write(&src, b"hello").unwrap();
        set_mtime(&src, 1_600_000_000);
        let dest = d.path().join("sub").join("a.bin");
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let out = move_no_overwrite(&src, &dest).unwrap();
        assert!(out.metadata_preserved);
        assert!(!src.exists());
        assert_eq!(fs::read(&dest).unwrap(), b"hello");
        assert_eq!(mtime_secs(&dest), Some(1_600_000_000));
    }

    #[test]
    fn copy_path_verifies_and_restores_mtime() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("big.dat");
        fs::write(&src, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
        set_mtime(&src, 1_500_000_000);
        let dest = d.path().join("out.dat");
        let out = copy_then_remove(&src, &dest).unwrap();
        assert_eq!(out.method, MoveMethod::Copy);
        assert!(!src.exists());
        assert_eq!(fs::metadata(&dest).unwrap().len(), 3 * 1024 * 1024 + 5);
        assert_eq!(mtime_secs(&dest), Some(1_500_000_000));
        // No temp files left behind.
        let leftovers: Vec<_> = fs::read_dir(d.path()).unwrap().flatten().filter(|e| is_temp_file(&e.path())).collect();
        assert!(leftovers.is_empty());
    }
}
