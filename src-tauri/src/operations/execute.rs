//! Runs a confirmed plan. Every step is journaled before and after it happens.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::filesystem::mover::{self, key, move_no_overwrite, occupied, unique_name, MoveError};
use crate::filesystem::scanner::rel;
use crate::journal::{Entry, Journal};
use crate::planner::{ConflictPolicy, Plan, PlanItem};

pub const REPLACED_DIR: &str = ".filesorter-replaced";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    Moved,
    Skipped,
    Failed,
    NotRun,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemResult {
    pub id: u32,
    pub file_name: String,
    pub status: ItemStatus,
    pub destination: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationReport {
    pub op_id: String,
    pub moved: u64,
    pub skipped: u64,
    pub failed: u64,
    pub not_run: u64,
    pub cancelled: bool,
    pub copied_across_volumes: u64,
    pub metadata_not_preserved: u64,
    pub items: Vec<ItemResult>,
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Creates `dir` and its missing ancestors up to `root`, journaling each new one.
fn ensure_dir(dir: &Path, root: &Path, journal: &mut Journal) -> std::io::Result<()> {
    let mut missing = Vec::new();
    let mut cur = dir.to_path_buf();
    while !cur.exists() && cur.starts_with(root) {
        missing.push(cur.clone());
        if !cur.pop() {
            break;
        }
    }
    for d in missing.into_iter().rev() {
        match fs::create_dir(&d) {
            Ok(()) => journal.append(&Entry::Dir { path: d })?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn mtime_of(p: &Path) -> Option<i64> {
    mover::mtime_secs(p)
}

pub fn execute(
    plan: &Plan,
    selected: &HashSet<u32>,
    confirm_replace: bool,
    journal_dir: &Path,
    op_id: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &ItemResult),
) -> Result<OperationReport, String> {
    let policy = plan.options.conflict_policy;
    if policy == ConflictPolicy::Replace && !confirm_replace {
        return Err("Replacing existing files needs a separate confirmation.".into());
    }
    let chosen: Vec<&PlanItem> = plan.items.iter().filter(|i| selected.contains(&i.id)).collect();
    let total = chosen.len();
    let mut journal = Journal::create(journal_dir, op_id).map_err(|e| format!("Could not start the operation log: {e}"))?;
    journal
        .append(&Entry::Header {
            op_id: op_id.into(),
            created_at: now(),
            source_root: plan.source_root.clone(),
            destination_root: plan.destination_root.clone(),
            total: total as u64,
        })
        .map_err(|e| format!("Could not write the operation log: {e}"))?;

    let mut report = OperationReport {
        op_id: op_id.into(),
        moved: 0,
        skipped: 0,
        failed: 0,
        not_run: 0,
        cancelled: false,
        copied_across_volumes: 0,
        metadata_not_preserved: 0,
        items: Vec::with_capacity(total),
    };
    let mut reserved: HashSet<String> = HashSet::new();

    for (n, item) in chosen.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            for rest in &chosen[n..] {
                report.not_run += 1;
                report.items.push(ItemResult {
                    id: rest.id,
                    file_name: rest.file_name.clone(),
                    status: ItemStatus::NotRun,
                    destination: None,
                    message: Some("Stopped before this file".into()),
                });
            }
            break;
        }
        let result = run_one(plan, item, policy, op_id, &mut journal, &mut reserved);
        let result = match result {
            Ok(r) => r,
            Err(e) => {
                // The journal itself failed: stop rather than move files untracked.
                report.failed += 1;
                let r = ItemResult {
                    id: item.id,
                    file_name: item.file_name.clone(),
                    status: ItemStatus::Failed,
                    destination: None,
                    message: Some(format!("Stopped: could not write the operation log ({e})")),
                };
                progress(n + 1, total, &r);
                report.items.push(r);
                report.cancelled = true;
                break;
            }
        };
        match result.0.status {
            ItemStatus::Moved => {
                report.moved += 1;
                if let Some(o) = &result.1 {
                    if o.method == mover::MoveMethod::Copy {
                        report.copied_across_volumes += 1;
                    }
                    if !o.metadata_preserved {
                        report.metadata_not_preserved += 1;
                    }
                }
            }
            ItemStatus::Skipped => report.skipped += 1,
            ItemStatus::Failed => report.failed += 1,
            ItemStatus::NotRun => report.not_run += 1,
        }
        progress(n + 1, total, &result.0);
        report.items.push(result.0);
    }
    let _ = journal.append(&Entry::End {
        moved: report.moved,
        skipped: report.skipped,
        failed: report.failed,
        cancelled: report.cancelled,
        finished_at: now(),
    });
    eprintln!(
        "[file-sorter] op={op_id} moved={} skipped={} failed={} cancelled={}",
        report.moved, report.skipped, report.failed, report.cancelled
    );
    Ok(report)
}

type One = (ItemResult, Option<mover::MoveOutcome>);

fn run_one(
    plan: &Plan,
    item: &PlanItem,
    policy: ConflictPolicy,
    op_id: &str,
    journal: &mut Journal,
    reserved: &mut HashSet<String>,
) -> std::io::Result<One> {
    let seq = item.id;
    let mk = |status, dest: Option<&Path>, msg: Option<String>| ItemResult {
        id: item.id,
        file_name: item.file_name.clone(),
        status,
        destination: dest.map(|d| rel(&plan.destination_root, d)),
        message: msg,
    };
    let skip = |journal: &mut Journal, reason: &str| -> std::io::Result<One> {
        journal.append(&Entry::Skipped { seq, src: item.source.clone(), reason: reason.into() })?;
        Ok((mk(ItemStatus::Skipped, None, Some(reason.into())), None))
    };

    if !item.will_move {
        return skip(journal, item.note.as_deref().unwrap_or("Not moved"));
    }
    match fs::symlink_metadata(&item.source) {
        Ok(m) if m.is_file() => {}
        Ok(_) => return skip(journal, "No longer a regular file"),
        Err(e) => {
            let msg = mover::describe_io(&e);
            journal.append(&Entry::Failed { seq, error: msg.clone() })?;
            return Ok((mk(ItemStatus::Failed, None, Some(msg)), None));
        }
    }
    if let Err(e) = ensure_dir(&item.destination_dir, &plan.destination_root, journal) {
        let msg = format!("Could not create the folder: {}", mover::describe_io(&e));
        journal.append(&Entry::Failed { seq, error: msg.clone() })?;
        return Ok((mk(ItemStatus::Failed, None, Some(msg)), None));
    }

    let natural = item.destination_dir.join(&item.file_name);
    let mut target = natural.clone();
    let mut backup: Option<PathBuf> = None;
    if occupied(&target) || reserved.contains(&key(&target)) {
        let from_this_run = reserved.contains(&key(&target));
        match policy {
            ConflictPolicy::Skip => return skip(journal, "A file with this name is already there"),
            ConflictPolicy::Replace if !from_this_run && fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) => {
                let b = plan
                    .destination_root
                    .join(REPLACED_DIR)
                    .join(op_id)
                    .join(format!("{seq}-{}", item.file_name));
                backup = Some(b);
            }
            _ => target = unique_name(&item.destination_dir, &item.file_name, reserved),
        }
    }

    for _attempt in 0..5 {
        journal.append(&Entry::Begin { seq, src: item.source.clone(), dest: target.clone(), backup: backup.clone() })?;
        if let Some(b) = &backup
            && let Err(e) = b.parent().map(fs::create_dir_all).transpose().map_err(MoveError::Io).and_then(|_| move_no_overwrite(&target, b)) {
                let msg = format!("Could not set the existing file aside: {e}");
                journal.append(&Entry::Failed { seq, error: msg.clone() })?;
                return Ok((mk(ItemStatus::Failed, None, Some(msg)), None));
            }
        match move_no_overwrite(&item.source, &target) {
            Ok(outcome) => {
                let size = fs::metadata(&target).map(|m| m.len()).unwrap_or(item.size);
                journal.append(&Entry::Done { seq, size, mtime: mtime_of(&target), metadata_preserved: outcome.metadata_preserved })?;
                reserved.insert(key(&target));
                let note = (!outcome.metadata_preserved)
                    .then(|| "Moved, but timestamps or permissions could not be fully preserved".to_string());
                return Ok((mk(ItemStatus::Moved, Some(&target), note), Some(outcome)));
            }
            Err(MoveError::DestinationExists) => {
                // Someone created the name between our check and the move.
                if let Some(b) = backup.take() {
                    let _ = move_no_overwrite(&b, &target);
                }
                if policy == ConflictPolicy::Skip {
                    return skip(journal, "A file with this name appeared during the move");
                }
                // The next Begin for this seq supersedes this one in the journal.
                target = unique_name(&item.destination_dir, &item.file_name, reserved);
            }
            Err(e) => {
                if let Some(b) = backup.take() {
                    let _ = move_no_overwrite(&b, &target);
                }
                let msg = e.to_string();
                journal.append(&Entry::Failed { seq, error: msg.clone() })?;
                return Ok((mk(ItemStatus::Failed, None, Some(msg)), None));
            }
        }
    }
    let msg = "Could not find a free name after several tries".to_string();
    journal.append(&Entry::Failed { seq, error: msg.clone() })?;
    Ok((mk(ItemStatus::Failed, None, Some(msg)), None))
}
