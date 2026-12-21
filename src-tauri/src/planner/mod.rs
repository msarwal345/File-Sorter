//! Dry run: turns scanned files into proposed moves, flags conflicts, and
//! touches nothing on disk.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use chrono::{Datelike, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::classifier::Classifier;
use crate::filesystem::mover::{key, occupied};
use crate::filesystem::paths::safe_join;
use crate::filesystem::scanner::{rel, ScannedFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    /// Append " (1)", " (2)", ... to the incoming file.
    #[default]
    KeepBoth,
    Skip,
    /// Set aside the existing file (recoverable) and put the new one in its place.
    /// Requires a second confirmation at execution time.
    Replace,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlanOptions {
    /// None: organize inside the scanned folder.
    pub destination: Option<PathBuf>,
    pub by_date: bool,
    pub by_size: bool,
    pub conflict_policy: ConflictPolicy,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self { destination: None, by_date: false, by_size: false, conflict_policy: ConflictPolicy::KeepBoth }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conflict {
    /// A different file already has the destination name.
    ExistsOnDisk,
    /// Two scanned files would land on the same name.
    SameNameInBatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub id: u32,
    pub source: PathBuf,
    pub relative_source: String,
    pub file_name: String,
    pub extension: String,
    pub category: String,
    pub size: u64,
    pub modified: Option<i64>,
    /// Folder the file will go into.
    pub destination_dir: PathBuf,
    /// Final path as it would be if run right now (after conflict policy).
    pub destination: PathBuf,
    pub relative_destination: String,
    pub conflict: Option<Conflict>,
    /// False when the policy skips it or it is already where it belongs.
    pub will_move: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategorySummary {
    pub name: String,
    pub count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub source_root: PathBuf,
    pub destination_root: PathBuf,
    pub options: PlanOptions,
    pub items: Vec<PlanItem>,
    pub categories: Vec<CategorySummary>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub unknown_count: u64,
    pub conflict_count: u64,
    pub already_in_place: u64,
}

pub fn size_band(bytes: u64) -> &'static str {
    const MB: u64 = 1024 * 1024;
    match bytes {
        b if b < MB => "Small (under 1 MB)",
        b if b < 100 * MB => "Medium (1-100 MB)",
        b if b < 1024 * MB => "Large (100 MB-1 GB)",
        _ => "Huge (over 1 GB)",
    }
}

fn year_month(ts: Option<i64>) -> Option<(String, String)> {
    let dt = Utc.timestamp_opt(ts?, 0).single()?;
    Some((format!("{:04}", dt.year()), format!("{:02}", dt.month())))
}

pub fn build(
    id: String,
    source_root: &Path,
    files: &[ScannedFile],
    classifier: &Classifier,
    opts: &PlanOptions,
) -> Result<Plan, String> {
    let dest_root = opts.destination.clone().unwrap_or_else(|| source_root.to_path_buf());
    let mut items = Vec::with_capacity(files.len());
    // Lowercased destination -> first item id claiming it.
    let mut claimed: HashMap<String, u32> = HashMap::new();

    for (i, f) in files.iter().enumerate() {
        let category = classifier.classify(&f.path, None);
        let mut parts: Vec<String> = vec![category.clone()];
        if opts.by_date {
            match year_month(f.modified) {
                Some((y, m)) => {
                    parts.push(y);
                    parts.push(m);
                }
                None => parts.push("Unknown date".into()),
            }
        }
        if opts.by_size {
            parts.push(size_band(f.size).into());
        }
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        let dir = safe_join(&dest_root, &refs)?;
        let file_name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let natural = dir.join(&file_name);
        let extension = crate::classifier::extension_of(&f.path).unwrap_or_default();

        let mut item = PlanItem {
            id: i as u32,
            source: f.path.clone(),
            relative_source: rel(source_root, &f.path),
            file_name: file_name.clone(),
            extension,
            category,
            size: f.size,
            modified: f.modified,
            destination_dir: dir.clone(),
            destination: natural.clone(),
            relative_destination: rel(&dest_root, &natural),
            conflict: None,
            will_move: true,
            note: None,
        };

        if key(&natural) == key(&f.path) {
            item.will_move = false;
            item.note = Some("Already in the right folder".into());
            items.push(item);
            continue;
        }

        let conflict = if occupied(&natural) {
            Some(Conflict::ExistsOnDisk)
        } else if claimed.contains_key(&key(&natural)) {
            Some(Conflict::SameNameInBatch)
        } else {
            None
        };
        item.conflict = conflict;
        if conflict.is_some() {
            match opts.conflict_policy {
                ConflictPolicy::Skip => {
                    item.will_move = false;
                    item.note = Some("Skipped: a file with this name is already there".into());
                }
                ConflictPolicy::KeepBoth => {
                    item.note = Some("Will be renamed to keep both files".into());
                }
                ConflictPolicy::Replace if conflict == Some(Conflict::SameNameInBatch) => {
                    // Never replace one file from this batch with another.
                    item.note = Some("Will be renamed (same name as another file in this batch)".into());
                }
                ConflictPolicy::Replace => {
                    item.note = Some("Will replace the existing file (it is set aside, not deleted)".into());
                }
            }
        }
        if item.will_move && !claimed.contains_key(&key(&natural)) {
            claimed.insert(key(&natural), item.id);
        }
        items.push(item);
    }

    // Preview the final names for keep-both renames so users see them before running.
    let mut reserved: std::collections::HashSet<String> = claimed.keys().cloned().collect();
    for item in items.iter_mut() {
        let renames = item.will_move
            && match item.conflict {
                Some(Conflict::SameNameInBatch) => true,
                Some(Conflict::ExistsOnDisk) => opts.conflict_policy == ConflictPolicy::KeepBoth,
                None => false,
            };
        if renames {
            let p = crate::filesystem::mover::unique_name(&item.destination_dir, &item.file_name, &reserved);
            reserved.insert(key(&p));
            item.relative_destination = rel(&dest_root, &p);
            item.destination = p;
        }
    }

    let mut cats: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut total_bytes = 0;
    let mut unknown = 0;
    let mut conflicts = 0;
    let mut in_place = 0;
    for it in &items {
        let e = cats.entry(it.category.clone()).or_default();
        e.0 += 1;
        e.1 += it.size;
        total_bytes += it.size;
        if it.category == classifier.other() {
            unknown += 1;
        }
        if it.conflict.is_some() {
            conflicts += 1;
        }
        if it.note.as_deref() == Some("Already in the right folder") {
            in_place += 1;
        }
    }
    Ok(Plan {
        id,
        source_root: source_root.to_path_buf(),
        destination_root: dest_root,
        options: opts.clone(),
        total_files: items.len() as u64,
        items,
        categories: cats.into_iter().map(|(name, (count, bytes))| CategorySummary { name, count, bytes }).collect(),
        total_bytes,
        unknown_count: unknown,
        conflict_count: conflicts,
        already_in_place: in_place,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::{default_config, Classifier};
    use std::fs;

    fn sf(p: PathBuf, size: u64) -> ScannedFile {
        ScannedFile { path: p, size, modified: Some(1_766_000_000) } // Dec 2025
    }

    #[test]
    fn plans_categories_dates_and_conflicts() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir_all(r.join("Documents")).unwrap();
        fs::write(r.join("Documents/report.pdf"), b"old").unwrap();
        fs::create_dir_all(r.join("sub")).unwrap();
        let files = vec![
            sf(r.join("report.pdf"), 10),
            sf(r.join("sub/report.pdf"), 10),
            sf(r.join("pic.PNG"), 5),
            sf(r.join("Documents/already.txt"), 1),
            sf(r.join("weird.zzz"), 1),
        ];
        let c = Classifier::new(&default_config()).unwrap();
        let plan = build("p".into(), r, &files, &c, &PlanOptions::default()).unwrap();
        let by = |n: &str| plan.items.iter().find(|i| i.relative_source.replace('\\', "/") == n).unwrap();

        assert_eq!(by("report.pdf").conflict, Some(Conflict::ExistsOnDisk));
        assert_eq!(by("report.pdf").destination.file_name().unwrap(), "report (1).pdf");
        assert_eq!(by("sub/report.pdf").destination.file_name().unwrap(), "report (2).pdf");
        assert_eq!(by("pic.PNG").destination, r.join("Images").join("pic.PNG"));
        assert!(!by("Documents/already.txt").will_move);
        assert_eq!(by("weird.zzz").category, "Other");
        assert_eq!(plan.unknown_count, 1);
        assert_eq!(plan.already_in_place, 1);
        // Planning must not create anything.
        assert!(!r.join("Images").exists());

        let opts = PlanOptions { by_date: true, conflict_policy: ConflictPolicy::Skip, ..Default::default() };
        let plan = build("p".into(), r, &files, &c, &opts).unwrap();
        let pic = plan.items.iter().find(|i| i.file_name == "pic.PNG").unwrap();
        assert_eq!(pic.destination, r.join("Images").join("2025").join("12").join("pic.PNG"));
    }

    #[test]
    fn skip_policy_skips_disk_conflicts() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir_all(r.join("Documents")).unwrap();
        fs::write(r.join("Documents/a.pdf"), b"old").unwrap();
        let files = vec![sf(r.join("a.pdf"), 1)];
        let c = Classifier::new(&default_config()).unwrap();
        let opts = PlanOptions { conflict_policy: ConflictPolicy::Skip, ..Default::default() };
        let plan = build("p".into(), r, &files, &c, &opts).unwrap();
        assert!(!plan.items[0].will_move);
    }
}
