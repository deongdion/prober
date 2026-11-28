//! Desktop app: a window to browse an input's decompiled classes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod api;

fn main() -> anyhow::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(api::Open::default())
        .manage(agent::Agent::default())
        .setup(|app| {
            agent::tidy(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            api::about,
            api::startup_input,
            api::pick_input,
            api::open,
            api::is_open,
            api::class_text,
            api::class_code,
            api::class_smali,
            api::search,
            api::cancel_search,
            agent::agent_ask,
            agent::agent_cancel,
            agent::agent_floor
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            // The agent running, and what it started, ended with the app.
            if let tauri::RunEvent::Exit = event {
                use tauri::Manager;
                app.state::<agent::Agent>().stop();
            }
        });
    Ok(())
}
