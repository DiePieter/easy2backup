// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The snapshot helper is a copy of this program started in a special mode.
    if let Some(code) = easy2backup_lib::shadow::handle_helper_args() {
        std::process::exit(code);
    }
    easy2backup_lib::run()
}
