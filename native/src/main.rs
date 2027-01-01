#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod agent_bridge;
#[cfg(windows)]
mod agent_frames;
#[cfg(windows)]
mod agent_input;
#[cfg(windows)]
mod agent_page;
#[cfg(windows)]
mod agent_tabs;
mod page_motion;
mod bookmarks;
mod external_uri;
#[cfg(windows)]
mod caption;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod screenshot_preview;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod clip;
#[cfg(windows)]
mod chrome_store;
mod codex_access;
#[cfg(windows)]
mod codex_mcp;
mod download_organization;
mod downloads;
#[cfg(windows)]
mod error_page;
#[cfg(windows)]
mod extension_view;
#[cfg(windows)]
mod extensions;
#[cfg(windows)]
mod default_browser;
#[cfg(windows)]
mod favicon;
#[cfg(windows)]
mod find;
#[cfg(windows)]
mod frame;
#[cfg(windows)]
mod glass;
mod history;
mod history_search;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod touchpad;
#[cfg(windows)]
mod https;
mod model;
mod new_tab;
mod onboarding;
#[cfg(windows)]
mod page_menu;
#[cfg(windows)]
mod page_output;
// The Linux host still reads the shared import records and reader preferences.
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod import;
#[cfg(windows)]
mod import_store;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod inprivate;
mod layout;
#[cfg(windows)]
mod passwords;
mod permissions;
mod pin_folders;
#[cfg(windows)]
mod preview;
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod reader;
#[cfg(windows)]
mod read_aloud;
#[cfg(windows)]
mod resize_motion;
#[cfg(windows)]
mod resize_surface;
#[cfg(windows)]
mod shadow;
#[cfg(windows)]
mod sidebar;
#[cfg(windows)]
mod site;
mod settings;
mod session_writer;
mod state_snapshot;
#[cfg(windows)]
mod sleep;
mod storage;
#[cfg(windows)]
mod split;
#[cfg(windows)]
mod suggestions;
#[cfg(windows)]
mod thumbnails;
mod update_cache;
mod update_task;
#[cfg(windows)]
mod update_install;
#[cfg(windows)]
mod updates;
#[cfg(windows)]
mod web_script;
#[cfg(windows)]
mod web_settings;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(windows)]
fn main() {
    if inprivate::run_helper() || codex_mcp::run_helper() {
        return;
    }
    if update_install::run_helper() {
        return;
    }
    if let Err(e) = host::run(update_install::startup_message()) {
        eprintln!("Rove: {e}");
        let _ = std::fs::write(std::env::temp_dir().join("rove-error.log"), e.to_string());
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match linux::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Rove: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
compile_error!("Rove supports Windows and Linux desktop targets");
