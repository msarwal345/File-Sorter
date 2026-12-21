//! Typed Tauri commands. Frontend mirror: `src/types/api.ts`.
//!
//! Least privilege: the backend only scans or writes inside folders the user
//! granted through a native picker in this session (or the demo/mobile
//! workspace it created itself). Paths typed into the webview are not trusted.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_dialog::DialogExt;

use crate::classifier::{default_config, CategoryConfig, Classifier};
use crate::filesystem::paths::{is_within, normalize, protected_reason};
use crate::filesystem::scanner::{self, ScanIssue, ScanOptions, ScannedFile};
use crate::journal::{self, OperationSummary};
use crate::operations::execute::{self, ItemResult, OperationReport};
use crate::operations::undo::{self, RecoveryNote, UndoReport};
use crate::planner::{self, Plan, PlanOptions};

#[derive(Default)]
pub struct AppState {
    granted: Mutex<Vec<PathBuf>>,
    scan: Mutex<Option<(PathBuf, Vec<ScannedFile>)>>,
    plan: Mutex<Option<Plan>>,
    recovery: Mutex<Vec<RecoveryNote>>,
    scan_cancel: AtomicBool,
    exec_cancel: AtomicBool,
    busy: AtomicBool,
    /// Tests point app data/config here instead of the real per-user folders.
    data_dir_override: Option<PathBuf>,
}

impl AppState {
    pub fn with_recovery(notes: Vec<RecoveryNote>) -> Self {
        Self { recovery: Mutex::new(notes), ..Default::default() }
    }
    #[cfg(test)]
    pub fn for_tests(data_dir: PathBuf) -> Self {
        Self { data_dir_override: Some(data_dir), ..Default::default() }
    }
    fn grant(&self, p: &Path) {
        let mut g = self.granted.lock().unwrap();
        if !g.iter().any(|x| x == p) {
            g.push(p.to_path_buf());
        }
    }
    fn is_granted(&self, p: &Path) -> bool {
        self.granted.lock().unwrap().iter().any(|g| is_within(g, p))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub categories: CategoryConfig,
    pub scan: ScanOptions,
    pub organize: PlanOptions,
}

impl Default for Settings {
    fn default() -> Self {
        Self { categories: default_config(), scan: ScanOptions::default(), organize: PlanOptions::default() }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub path: String,
    pub name: String,
    pub protected_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub os: String,
    pub mobile: bool,
    pub can_pick_folders: bool,
    /// On mobile: the app's own folder that we organize (visible in the Files app on iOS).
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanSummary {
    pub root: String,
    pub file_count: u64,
    pub skipped: u64,
    pub issues: Vec<ScanIssue>,
    pub cancelled: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanProgress {
    found: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OrganizeProgress<'a> {
    done: usize,
    total: usize,
    item: &'a ItemResult,
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn journal_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    if let Some(d) = &app.state::<AppState>().data_dir_override {
        return Ok(d.join("journal"));
    }
    Ok(app.path().app_data_dir().map_err(err)?.join("journal"))
}

fn settings_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    if let Some(d) = &app.state::<AppState>().data_dir_override {
        return Ok(d.join("settings.json"));
    }
    Ok(app.path().app_config_dir().map_err(err)?.join("settings.json"))
}

fn folder_info<R: Runtime>(app: &AppHandle<R>, p: &Path) -> FolderInfo {
    let home = app.path().home_dir().ok();
    FolderInfo {
        path: p.to_string_lossy().into_owned(),
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string_lossy().into_owned()),
        protected_reason: protected_reason(p, home.as_deref()),
    }
}

fn mobile_workspace<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let base = app
        .path()
        .document_dir()
        .or_else(|_| app.path().app_local_data_dir())
        .map_err(err)?;
    let ws = base.join("File Sorter");
    fs::create_dir_all(&ws).map_err(err)?;
    Ok(ws)
}

#[tauri::command]
pub fn platform_info<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> PlatformInfo {
    let mobile = cfg!(mobile);
    let workspace = if mobile {
        mobile_workspace(&app).ok().inspect(|w| state.grant(w)).map(|w| w.to_string_lossy().into_owned())
    } else {
        None
    };
    PlatformInfo { os: std::env::consts::OS.into(), mobile, can_pick_folders: cfg!(any(desktop, target_os = "android")), workspace }
}

#[tauri::command]
pub fn load_settings<R: Runtime>(app: AppHandle<R>) -> Result<Settings, String> {
    let p = settings_path(&app)?;
    match fs::read(&p) {
        Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes) {
            Ok(s) if Classifier::new(&s.categories).is_ok() => Ok(s),
            _ => Ok(Settings::default()),
        },
        Err(_) => Ok(Settings::default()),
    }
}

#[tauri::command]
pub fn default_settings() -> Settings {
    Settings::default()
}

/// Validates and writes settings atomically (temp file + rename).
#[tauri::command]
pub fn save_settings<R: Runtime>(app: AppHandle<R>, settings: Settings) -> Result<Vec<String>, String> {
    let c = Classifier::new(&settings.categories)?;
    let p = settings_path(&app)?;
    fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&settings).map_err(err)?).map_err(err)?;
    fs::rename(&tmp, &p).map_err(err)?;
    Ok(c
        .duplicates
        .iter()
        .map(|(ext, winner, loser)| format!(".{ext} is listed in both {winner} and {loser}; {winner} wins"))
        .collect())
}

/// Opens the native folder picker. The chosen folder is remembered as granted.
#[tauri::command]
#[cfg_attr(target_os = "ios", allow(unreachable_code, unused_variables))]
pub async fn pick_folder<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Option<FolderInfo>, String> {
    #[cfg(desktop)]
    let picked = match app.dialog().file().blocking_pick_folder() {
        Some(fp) => Some(fp.into_path().map_err(err)?),
        None => None,
    };
    #[cfg(target_os = "android")]
    let picked = crate::android::pick_folder(&app)?;
    #[cfg(target_os = "ios")]
    let picked: Option<PathBuf> = {
        let _ = &state;
        return Err("Folder picking is not available on iOS; use the File Sorter folder in the Files app.".into());
    };
    let Some(p) = picked else { return Ok(None) };
    let p = fs::canonicalize(&p).unwrap_or(p);
    if !p.is_dir() {
        return Err("That folder could not be opened. Check that File Sorter has file access.".into());
    }
    state.grant(&p);
    Ok(Some(folder_info(&app, &p)))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub imported: u64,
    pub failed: Vec<String>,
}

/// Mobile: copy files chosen in the system picker into the workspace so they
/// can be organized there. Originals stay untouched in their own app/provider.
#[tauri::command]
pub async fn import_files<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<ImportReport, String> {
    let ws = mobile_workspace(&app)?;
    state.grant(&ws);
    let picked = app.dialog().file().blocking_pick_files();
    let mut rep = ImportReport { imported: 0, failed: vec![] };
    let mut reserved = HashSet::new();
    for fp in picked.unwrap_or_default() {
        let label = fp.to_string();
        match fp.into_path() {
            Ok(src) => {
                let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
                let dest = crate::filesystem::mover::unique_name(&ws, &name, &reserved);
                reserved.insert(crate::filesystem::mover::key(&dest));
                match fs::OpenOptions::new().write(true).create_new(true).open(&dest).and_then(|mut out| {
                    let mut inp = fs::File::open(&src)?;
                    std::io::copy(&mut inp, &mut out).map(|_| ())
                }) {
                    Ok(()) => rep.imported += 1,
                    Err(e) => {
                        let _ = fs::remove_file(&dest);
                        rep.failed.push(format!("{name}: {e}"));
                    }
                }
            }
            Err(_) => rep.failed.push(format!(
                "{label}: this storage provider only gives a content link, which this version cannot copy"
            )),
        }
    }
    Ok(rep)
}

/// Creates a temp folder full of sample files, for trying the app safely.
#[tauri::command]
pub fn create_demo_folder<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<FolderInfo, String> {
    let base = if cfg!(mobile) { mobile_workspace(&app)? } else { std::env::temp_dir() };
    let dir = base.join(format!("file-sorter-demo-{}", execute::now()));
    let dir = crate::demo::create(&dir).map_err(err)?;
    state.grant(&dir);
    Ok(folder_info(&app, &dir))
}

#[tauri::command]
pub async fn scan_folder<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    root: String,
    options: ScanOptions,
    allow_protected: bool,
) -> Result<ScanSummary, String> {
    let root = normalize(Path::new(&root));
    if !state.is_granted(&root) {
        return Err("Choose this folder with the folder picker first.".into());
    }
    if !root.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    let info = folder_info(&app, &root);
    if let Some(reason) = info.protected_reason.filter(|_| !allow_protected) {
        return Err(format!("Protected location: {reason}"));
    }
    if state.busy.load(Ordering::SeqCst) {
        return Err("Another operation is running.".into());
    }
    state.scan_cancel.store(false, Ordering::SeqCst);
    *state.plan.lock().unwrap() = None;
    let app2 = app.clone();
    let root2 = root.clone();
    let out = tauri::async_runtime::spawn_blocking(move || {
        let st = app2.state::<AppState>();
        scanner::scan(&root2, &options, &st.scan_cancel, 250, |found| {
            let _ = app2.emit("scan-progress", ScanProgress { found });
        })
    })
    .await
    .map_err(err)?;
    let summary = ScanSummary {
        root: root.to_string_lossy().into_owned(),
        file_count: out.files.len() as u64,
        skipped: out.skipped,
        issues: out.issues,
        cancelled: out.cancelled,
    };
    *state.scan.lock().unwrap() = if out.cancelled { None } else { Some((root, out.files)) };
    Ok(summary)
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>) {
    state.scan_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn build_plan<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    categories: CategoryConfig,
    options: PlanOptions,
    allow_protected: bool,
) -> Result<Plan, String> {
    let guard = state.scan.lock().unwrap();
    let Some((root, files)) = guard.as_ref() else { return Err("Scan a folder first.".into()) };
    let mut options = options;
    if let Some(dest) = &options.destination {
        let dest = normalize(dest);
        if !state.is_granted(&dest) {
            return Err("Choose the destination with the folder picker first.".into());
        }
        if !dest.is_dir() {
            return Err("The destination folder does not exist.".into());
        }
        if let Some(r) = folder_info(&app, &dest).protected_reason
            && !allow_protected {
                return Err(format!("Protected destination: {r}"));
            }
        options.destination = Some(dest);
    }
    let classifier = Classifier::new(&categories)?;
    let id = format!("plan-{}", execute::now());
    let plan = planner::build(id, root, files, &classifier, &options)?;
    *state.plan.lock().unwrap() = Some(plan.clone());
    Ok(plan)
}

/// Executes the last dry-run plan (the frontend cannot inject paths; it only
/// selects plan item ids).
#[tauri::command]
pub async fn execute_plan<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    plan_id: String,
    selected_ids: Vec<u32>,
    confirm_replace: bool,
) -> Result<OperationReport, String> {
    let plan = state.plan.lock().unwrap().clone();
    let Some(plan) = plan.filter(|p| p.id == plan_id) else {
        return Err("The preview is out of date. Run the preview again before organizing.".into());
    };
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Another operation is running.".into());
    }
    state.exec_cancel.store(false, Ordering::SeqCst);
    let dir = journal_dir(&app)?;
    let op_id = format!("op-{}-{}", execute::now(), std::process::id());
    let app2 = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let st = app2.state::<AppState>();
        let selected: HashSet<u32> = selected_ids.into_iter().collect();
        execute::execute(&plan, &selected, confirm_replace, &dir, &op_id, &st.exec_cancel, |done, total, item| {
            let _ = app2.emit("organize-progress", OrganizeProgress { done, total, item });
        })
    })
    .await
    .map_err(err);
    state.busy.store(false, Ordering::SeqCst);
    // A plan is single-use: files have moved, so the preview must be rebuilt.
    *state.plan.lock().unwrap() = None;
    *state.scan.lock().unwrap() = None;
    res?
}

#[tauri::command]
pub fn cancel_execute(state: State<'_, AppState>) {
    state.exec_cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn list_history<R: Runtime>(app: AppHandle<R>) -> Result<Vec<OperationSummary>, String> {
    Ok(journal::list(&journal_dir(&app)?))
}

#[tauri::command]
pub async fn undo_operation<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    op_id: String,
    restore_with_suffix: bool,
) -> Result<UndoReport, String> {
    if state.busy.swap(true, Ordering::SeqCst) {
        return Err("Another operation is running.".into());
    }
    let dir = journal_dir(&app)?;
    let res = tauri::async_runtime::spawn_blocking(move || undo::undo(&dir, &op_id, restore_with_suffix))
        .await
        .map_err(err);
    state.busy.store(false, Ordering::SeqCst);
    *state.scan.lock().unwrap() = None;
    *state.plan.lock().unwrap() = None;
    res?
}

#[tauri::command]
pub fn take_recovery_notes(state: State<'_, AppState>) -> Vec<RecoveryNote> {
    std::mem::take(&mut *state.recovery.lock().unwrap())
}

/// Lets the user grant a destination folder for "organize into another folder".
#[tauri::command]
pub async fn pick_destination<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<Option<FolderInfo>, String> {
    pick_folder(app, state).await
}
