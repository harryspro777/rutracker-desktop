// Prevents an additional console window on Windows in release builds. This is
// a Linux-first application, but the attribute is harmless elsewhere.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    rutracker_desktop_lib::run();
}
