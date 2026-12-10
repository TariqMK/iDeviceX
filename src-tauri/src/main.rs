// iDeviceX entry point: runs the self-test with --self-test, otherwise opens the app.

// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--self-test") {
        std::process::exit(if idevicex_lib::self_test() { 0 } else { 1 });
    }
    idevicex_lib::run()
}
