#[cfg(target_os = "android")]
pub mod android;
pub mod classifier;
pub mod commands;
pub mod demo;
pub mod filesystem;
pub mod journal;
pub mod operations;
pub mod planner;

#[cfg(test)]
mod ipc_tests;

use tauri::{Builder, Manager, Runtime};

/// Plugins and commands, shared by the real app and the IPC tests.
pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    #[cfg(target_os = "android")]
    let builder = builder.plugin(android::init());
    builder.plugin(tauri_plugin_dialog::init()).invoke_handler(tauri::generate_handler![
        commands::platform_info,
        commands::load_settings,
        commands::save_settings,
        commands::default_settings,
        commands::pick_folder,
        commands::pick_destination,
        commands::import_files,
        commands::create_demo_folder,
        commands::scan_folder,
        commands::cancel_scan,
        commands::build_plan,
        commands::execute_plan,
        commands::cancel_execute,
        commands::list_history,
        commands::undo_operation,
        commands::take_recovery_notes,
    ])
}

/// One `generate_context!` per crate (it embeds an Info.plist symbol on macOS).
pub fn context<R: Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    register(tauri::Builder::default())
        .setup(|app| {
            // Finish or roll back any move interrupted by a crash or power loss.
            let notes = app
                .path()
                .app_data_dir()
                .map(|d| operations::undo::recover(&d.join("journal")))
                .unwrap_or_default();
            app.manage(commands::AppState::with_recovery(notes));
            Ok(())
        })
        .run(context())
        .expect("error while running File Sorter");
}
