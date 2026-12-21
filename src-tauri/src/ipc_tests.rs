//! End-to-end through Tauri's IPC layer (mock runtime), sending the same JSON
//! argument shapes as `src/services/tauriBackend.ts`. Catches contract drift
//! between the TypeScript types and the Rust commands.

use serde_json::{json, Value};
use std::path::Path;
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{WebviewWindow, WebviewWindowBuilder};

use crate::commands::AppState;

fn call(w: &WebviewWindow<tauri::test::MockRuntime>, cmd: &str, args: Value) -> Result<Value, Value> {
    let req = InvokeRequest {
        cmd: cmd.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: if cfg!(any(windows, target_os = "android")) { "http://tauri.localhost" } else { "tauri://localhost" }
            .parse()
            .unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    get_ipc_response(w, req).map(|b| b.deserialize::<Value>().unwrap())
}

#[test]
fn full_workflow_over_ipc() {
    let data = tempfile::tempdir().unwrap();
    let app = crate::register(mock_builder())
        .manage(AppState::for_tests(data.path().to_path_buf()))
        .build(crate::context())
        .unwrap();
    let w = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();

    // Only granted folders can be scanned.
    let settings = call(&w, "default_settings", json!({})).unwrap();
    let denied = call(&w, "scan_folder", json!({ "root": "/tmp", "options": settings["scan"], "allowProtected": false }));
    assert!(denied.is_err());

    let folder = call(&w, "create_demo_folder", json!({})).unwrap();
    let root = folder["path"].as_str().unwrap().to_string();
    let _cleanup = Cleanup(root.clone().into());

    let summary = call(&w, "scan_folder", json!({ "root": root, "options": settings["scan"], "allowProtected": false })).unwrap();
    assert!(summary["fileCount"].as_u64().unwrap() >= 30, "{summary}");

    let plan = call(
        &w,
        "build_plan",
        json!({ "categories": settings["categories"], "options": settings["organize"], "allowProtected": false }),
    )
    .unwrap();
    let ids: Vec<u64> = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["willMove"].as_bool().unwrap())
        .map(|i| i["id"].as_u64().unwrap())
        .collect();
    assert!(plan["conflictCount"].as_u64().unwrap() >= 1, "demo includes a name conflict");

    let report = call(
        &w,
        "execute_plan",
        json!({ "planId": plan["id"], "selectedIds": ids, "confirmReplace": false }),
    )
    .unwrap();
    assert_eq!(report["failed"], 0, "{report}");
    assert_eq!(report["moved"].as_u64().unwrap() as usize, ids.len());

    let r = Path::new(&root);
    for p in [
        "Documents/Quarterly report.pdf",
        "Documents/notes.txt",
        "Documents/notes (1).txt",
        "Images/holiday.JPG",
        "Videos/clip.mp4",
        "Audio/podcast.mp3",
        "Spreadsheets/budget.xlsx",
        "Presentations/pitch.pptx",
        "Archives/backup.tar.gz",
        "Code/script.py",
        "Executables/setup.exe",
        "Disk Images/installer.dmg",
        "Fonts/Inter.ttf",
        "3D and CAD/bracket.stl",
        "Ebooks/comic.mobi",
        "Other/mystery-file.xyz",
        "Other/no_extension",
        "Audio/song.flac",
    ] {
        assert!(r.join(p).is_file(), "missing {p}");
    }
    assert_eq!(std::fs::read_to_string(r.join("Documents/notes.txt")).unwrap(), "Already here before sorting\n");

    // The plan is single-use.
    assert!(call(&w, "execute_plan", json!({ "planId": plan["id"], "selectedIds": ids, "confirmReplace": false })).is_err());

    let history = call(&w, "list_history", json!({})).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    let op = history[0]["opId"].clone();

    let undo = call(&w, "undo_operation", json!({ "opId": op, "restoreWithSuffix": false })).unwrap();
    assert_eq!(undo["failed"], 0, "{undo}");
    assert_eq!(undo["restored"], report["moved"]);
    assert!(r.join("Quarterly report.pdf").is_file());
    assert!(r.join("nested/deeper/song.flac").is_file());
    assert!(!r.join("Images").exists());

    let saved = call(&w, "save_settings", json!({ "settings": settings })).unwrap();
    assert!(saved.as_array().unwrap().is_empty());
    assert!(data.path().join("settings.json").is_file());
}

struct Cleanup(std::path::PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
