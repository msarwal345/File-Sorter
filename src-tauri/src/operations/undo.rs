//! Undo and crash recovery, both driven by the journal.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::execute::now;
use crate::filesystem::mover::{self, move_no_overwrite, occupied, unique_name};
use crate::journal::{self, Entry, Journal};

#[derive(Debug, Default, Clone)]
struct Record {
    src: PathBuf,
    dest: PathBuf,
    backup: Option<PathBuf>,
    done: Option<(u64, Option<i64>)>,
    failed: bool,
    recovered: Option<String>,
    undone: bool,
}

fn records(entries: &[Entry]) -> (BTreeMap<u32, Record>, Vec<PathBuf>) {
    let mut map: BTreeMap<u32, Record> = BTreeMap::new();
    let mut dirs = Vec::new();
    for e in entries {
        match e {
            Entry::Begin { seq, src, dest, backup } => {
                let r = map.entry(*seq).or_default();
                r.src = src.clone();
                r.dest = dest.clone();
                r.backup = backup.clone();
            }
            Entry::Done { seq, size, mtime, .. } => map.entry(*seq).or_default().done = Some((*size, *mtime)),
            Entry::Failed { seq, .. } => map.entry(*seq).or_default().failed = true,
            Entry::Recovered { seq, outcome } => map.entry(*seq).or_default().recovered = Some(outcome.clone()),
            Entry::Undo { seq, error: None, .. } => map.entry(*seq).or_default().undone = true,
            Entry::Dir { path } => dirs.push(path.clone()),
            _ => {}
        }
    }
    (map, dirs)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoItem {
    pub file_name: String,
    pub restored_to: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoReport {
    pub op_id: String,
    pub restored: u64,
    pub failed: u64,
    /// Files whose original spot is taken; retry with `restore_with_suffix` to restore them as "name (1).ext".
    pub blocked_by_existing: u64,
    pub items: Vec<UndoItem>,
}

fn mtime_of(p: &Path) -> Option<i64> {
    mover::mtime_secs(p)
}

pub fn undo(journal_dir: &Path, op_id: &str, restore_with_suffix: bool) -> Result<UndoReport, String> {
    if op_id.contains(['/', '\\', '.']) {
        return Err("Invalid operation id".into());
    }
    let path = journal::path_for(journal_dir, op_id);
    let entries = journal::read(&path).map_err(|e| format!("Could not read the operation log: {e}"))?;
    if !entries.iter().any(|e| matches!(e, Entry::End { .. })) {
        return Err("This operation has not finished (or is being recovered). Restart the app and try again.".into());
    }
    let (recs, dirs) = records(&entries);
    let mut j = Journal::open(&path).map_err(|e| e.to_string())?;
    let mut report = UndoReport { op_id: op_id.into(), restored: 0, failed: 0, blocked_by_existing: 0, items: vec![] };
    let mut reserved = HashSet::new();

    for (seq, r) in recs.iter().rev() {
        let completed = r.done.is_some() || r.recovered.as_deref() == Some("completed");
        if !completed || r.undone {
            continue;
        }
        let name = r.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let fail = |j: &mut Journal, report: &mut UndoReport, msg: String| {
            let _ = j.append(&Entry::Undo { seq: *seq, restored_to: None, error: Some(msg.clone()) });
            report.failed += 1;
            report.items.push(UndoItem { file_name: name.clone(), restored_to: None, error: Some(msg) });
        };
        let Ok(meta) = fs::symlink_metadata(&r.dest) else {
            fail(&mut j, &mut report, "The file is no longer where it was organized to (moved, renamed or deleted since).".into());
            continue;
        };
        if let Some((size, mtime)) = r.done
            && (!meta.is_file() || meta.len() != size || (mtime.is_some() && mtime_of(&r.dest) != mtime)) {
                fail(&mut j, &mut report, "The file was changed after it was organized, so it was left where it is.".into());
                continue;
            }
        let mut target = r.src.clone();
        if occupied(&target) {
            if restore_with_suffix {
                let parent = target.parent().map(Path::to_path_buf).unwrap_or_default();
                target = unique_name(&parent, &name, &reserved);
            } else {
                report.blocked_by_existing += 1;
                fail(
                    &mut j,
                    &mut report,
                    "Another file now has this file's original name. Use \"Restore with a new name\" to put it back as a copy-safe name.".into(),
                );
                continue;
            }
        }
        if let Some(parent) = target.parent()
            && let Err(e) = fs::create_dir_all(parent) {
                fail(&mut j, &mut report, format!("Could not recreate the original folder: {}", mover::describe_io(&e)));
                continue;
            }
        match move_no_overwrite(&r.dest, &target) {
            Ok(_) => {
                reserved.insert(mover::key(&target));
                // Put back a file that was set aside by "replace".
                if let Some(b) = &r.backup
                    && b.exists() && !occupied(&r.dest) {
                        let _ = move_no_overwrite(b, &r.dest);
                        if let Some(p) = b.parent() {
                            let _ = fs::remove_dir(p);
                            let _ = p.parent().map(fs::remove_dir);
                        }
                    }
                let _ = j.append(&Entry::Undo { seq: *seq, restored_to: Some(target.clone()), error: None });
                report.restored += 1;
                report.items.push(UndoItem {
                    file_name: name.clone(),
                    restored_to: Some(target.to_string_lossy().into_owned()),
                    error: None,
                });
            }
            Err(e) => fail(&mut j, &mut report, e.to_string()),
        }
    }
    // Remove folders this operation created, deepest first, only if now empty.
    for d in dirs.iter().rev() {
        let _ = fs::remove_dir(d);
    }
    let _ = j.append(&Entry::UndoEnd { restored: report.restored, failed: report.failed, finished_at: now() });
    Ok(report)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryNote {
    pub op_id: String,
    pub file_name: String,
    pub outcome: String,
}

fn same_contents(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (fs::metadata(a), fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino() || (x.len() == y.len() && fs::read(a).ok() == fs::read(b).ok());
        }
        false
    }
    #[cfg(not(unix))]
    {
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(x), Ok(y)) if x.len() == y.len() => fs::read(a).ok() == fs::read(b).ok(),
            _ => false,
        }
    }
}

/// Removes our own leftover temp copies for `dest` (never user files).
fn clean_temps(dest: &Path) {
    let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) else { return };
    let prefix = format!(".{}.", name.to_string_lossy());
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(&prefix) && mover::is_temp_file(&e.path()) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Finishes or rolls back moves that were in flight when the app stopped.
/// Never deletes a user file: only our temp files, or a second hard link /
/// identical duplicate of a file that still exists at its original path.
pub fn recover(journal_dir: &Path) -> Vec<RecoveryNote> {
    let mut notes = vec![];
    let Ok(rd) = fs::read_dir(journal_dir) else { return notes };
    for e in rd.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let Ok(entries) = journal::read(&path) else { continue };
        if entries.iter().any(|e| matches!(e, Entry::End { .. })) {
            continue;
        }
        let Some(Entry::Header { op_id, .. }) = entries.first() else { continue };
        let Ok(mut j) = Journal::open(&path) else { continue };
        let (recs, _) = records(&entries);
        let (mut moved, mut failed) = (0, 0);
        for (seq, r) in recs {
            if r.done.is_some() {
                moved += 1;
                continue;
            }
            if r.failed || r.recovered.is_some() || r.dest.as_os_str().is_empty() {
                continue;
            }
            clean_temps(&r.dest);
            let src_there = occupied(&r.src);
            let dest_there = occupied(&r.dest);
            let outcome = match (src_there, dest_there) {
                (true, true) if same_contents(&r.src, &r.dest) => {
                    let _ = fs::remove_file(&r.dest);
                    "rolled back"
                }
                (true, true) => "left both files in place",
                (true, false) => "not moved",
                (false, true) => "completed",
                (false, false) => "file missing",
            };
            if let Some(b) = &r.backup
                && b.exists() && !occupied(&r.dest) {
                    let _ = move_no_overwrite(b, &r.dest);
                }
            if outcome == "completed" {
                moved += 1;
            } else {
                failed += 1;
            }
            let _ = j.append(&Entry::Recovered { seq, outcome: outcome.into() });
            notes.push(RecoveryNote {
                op_id: op_id.clone(),
                file_name: r.src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                outcome: outcome.into(),
            });
        }
        let _ = j.append(&Entry::End { moved, skipped: 0, failed, cancelled: true, finished_at: now() });
    }
    notes
}
