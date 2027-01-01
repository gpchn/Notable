#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(linker_messages)]

fn main() {
    if std::env::args().any(|arg| arg == "--mcp") {
        std::process::exit(notable_lib::run_mcp_bridge());
    }
    notable_lib::run()
}
