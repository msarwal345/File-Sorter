//! Append-only operation journal. One JSON-lines file per operation, synced to
//! disk after every line, so a crash leaves at most one torn trailing line,
//! which the reader ignores.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Entry {
    #[serde(rename_all = "camelCase")]
    Header { op_id: String, created_at: i64, source_root: PathBuf, destination_root: PathBuf, total: u64 },
    /// A folder this operation created (removed again on undo if empty).
    #[serde(rename_all = "camelCase")]
    Dir { path: PathBuf },
    /// Written before touching the file. `backup` is set when an existing file is set aside.
    #[serde(rename_all = "camelCase")]
    Begin { seq: u32, src: PathBuf, dest: PathBuf, backup: Option<PathBuf> },
    #[serde(rename_all = "camelCase")]
    Done { seq: u32, size: u64, mtime: Option<i64>, metadata_preserved: bool },
    #[serde(rename_all = "camelCase")]
    Failed { seq: u32, error: String },
    #[serde(rename_all = "camelCase")]
    Skipped { seq: u32, src: PathBuf, reason: String },
    #[serde(rename_all = "camelCase")]
    End { moved: u64, skipped: u64, failed: u64, cancelled: bool, finished_at: i64 },
    /// Startup recovery resolved an unfinished move.
    #[serde(rename_all = "camelCase")]
    Recovered { seq: u32, outcome: String },
    #[serde(rename_all = "camelCase")]
    Undo { seq: u32, restored_to: Option<PathBuf>, error: Option<String> },
    #[serde(rename_all = "camelCase")]
    UndoEnd { restored: u64, failed: u64, finished_at: i64 },
}

pub struct Journal {
    file: File,
    pub path: PathBuf,
}

impl Journal {
    pub fn create(dir: &Path, op_id: &str) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(format!("{op_id}.jsonl"));
        let file = OpenOptions::new().create_new(true).append(true).open(&path)?;
        Ok(Self { file, path })
    }

    pub fn open(path: &Path) -> std::io::Result<Self> {
        // If the last write was torn, start on a fresh line so new entries stay intact.
        let ends_clean = fs::read(path)?.last().is_none_or(|b| *b == b'\n');
        let mut file = OpenOptions::new().append(true).open(path)?;
        if !ends_clean {
            file.write_all(b"\n")?;
        }
        Ok(Self { file, path: path.to_path_buf() })
    }

    pub fn append(&mut self, e: &Entry) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(e).map_err(std::io::Error::other)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.sync_data()
    }
}

/// Reads every intact line; malformed lines (a torn final write) are skipped.
pub fn read(path: &Path) -> std::io::Result<Vec<Entry>> {
    let f = File::open(path)?;
    Ok(BufReader::new(f)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str::<Entry>(&l).ok())
        .collect())
}

pub fn path_for(dir: &Path, op_id: &str) -> PathBuf {
    dir.join(format!("{op_id}.jsonl"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationSummary {
    pub op_id: String,
    pub created_at: i64,
    pub source_root: String,
    pub destination_root: String,
    pub moved: u64,
    pub skipped: u64,
    pub failed: u64,
    pub finished: bool,
    pub cancelled: bool,
    pub undone: bool,
    pub restored: u64,
    pub interrupted: bool,
}

pub fn summarize(entries: &[Entry]) -> Option<OperationSummary> {
    let Some(Entry::Header { op_id, created_at, source_root, destination_root, .. }) = entries.first() else {
        return None;
    };
    let mut s = OperationSummary {
        op_id: op_id.clone(),
        created_at: *created_at,
        source_root: source_root.to_string_lossy().into_owned(),
        destination_root: destination_root.to_string_lossy().into_owned(),
        moved: 0,
        skipped: 0,
        failed: 0,
        finished: false,
        cancelled: false,
        undone: false,
        restored: 0,
        interrupted: false,
    };
    for e in entries {
        match e {
            Entry::Done { .. } => s.moved += 1,
            Entry::Failed { .. } => s.failed += 1,
            Entry::Skipped { .. } => s.skipped += 1,
            Entry::Recovered { outcome, .. } => {
                s.interrupted = true;
                if outcome == "completed" {
                    s.moved += 1;
                }
            }
            Entry::End { cancelled, .. } => {
                s.finished = true;
                s.cancelled = *cancelled;
            }
            Entry::Undo { error: None, .. } => s.restored += 1,
            Entry::UndoEnd { failed, .. } => s.undone = *failed == 0,
            _ => {}
        }
    }
    Some(s)
}

/// Newest first.
pub fn list(dir: &Path) -> Vec<OperationSummary> {
    let Ok(rd) = fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<_> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| read(&e.path()).ok())
        .filter_map(|entries| summarize(&entries))
        .collect();
    v.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.op_id.cmp(&a.op_id)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn torn_last_line_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        let mut j = Journal::create(d.path(), "op1").unwrap();
        j.append(&Entry::Header {
            op_id: "op1".into(),
            created_at: 1,
            source_root: "/a".into(),
            destination_root: "/a".into(),
            total: 1,
        })
        .unwrap();
        j.append(&Entry::Begin { seq: 0, src: "/a/x".into(), dest: "/a/D/x".into(), backup: None }).unwrap();
        drop(j);
        let mut f = OpenOptions::new().append(true).open(path_for(d.path(), "op1")).unwrap();
        f.write_all(b"{\"t\":\"done\",\"seq\":0,\"si").unwrap();
        let entries = read(&path_for(d.path(), "op1")).unwrap();
        assert_eq!(entries.len(), 2);
        let s = list(d.path());
        assert_eq!(s.len(), 1);
        assert!(!s[0].finished);

        let mut j = Journal::open(&path_for(d.path(), "op1")).unwrap();
        j.append(&Entry::Recovered { seq: 0, outcome: "completed".into() }).unwrap();
        assert_eq!(read(&path_for(d.path(), "op1")).unwrap().len(), 3);
    }
}
