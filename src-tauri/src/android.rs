//! Android folder access through the app's own Kotlin plugin
//! (gen/android/app/src/main/java/com/filesorter/app/FolderPickerPlugin.kt).

use std::path::PathBuf;

use serde::Deserialize;
use tauri::plugin::{Builder, PluginHandle, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

pub struct FolderPicker<R: Runtime>(PluginHandle<R>);

#[derive(Deserialize)]
struct Access {
    granted: bool,
}

#[derive(Deserialize)]
struct Picked {
    path: String,
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("folder-picker")
        .setup(|app, api| {
            let handle = api.register_android_plugin("com.filesorter.app", "FolderPickerPlugin")?;
            app.manage(FolderPicker(handle));
            Ok(())
        })
        .build()
}

/// Asks for file access if needed, then shows the system folder picker.
/// Ok(None) means the user cancelled.
pub fn pick_folder<R: Runtime>(app: &AppHandle<R>) -> Result<Option<PathBuf>, String> {
    let picker = app.state::<FolderPicker<R>>();
    let access: Access = picker.0.run_mobile_plugin("ensureAccess", ()).map_err(|e| e.to_string())?;
    if !access.granted {
        return Err("File Sorter needs file access to organize a folder. Allow \"All files access\" for File Sorter in Settings, then try again.".into());
    }
    match picker.0.run_mobile_plugin::<Picked>("pickFolder", ()) {
        Ok(p) => Ok(Some(PathBuf::from(p.path))),
        Err(e) if e.to_string().contains("cancelled") => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}
