//! Arbalete on //chrome (decision 0020, step 4): the app as a library Chromium loads
//! (`engine/README.md`), built with `--no-default-features --features chrome`. It holds what is
//! ported so far; the CEF build, `main.rs`, leaves it empty.
#![cfg(feature = "chrome")]

// The commands of the whole interface, of which this engine runs a few so far.
#[allow(dead_code)]
mod command;
mod command_bar;
#[path = "engine_chrome/mod.rs"]
mod engine;
// The settings, which only the commands name so far.
#[path = "chrome/overlay.rs"]
mod overlay;
#[allow(dead_code)]
mod settings;
mod sidebar_state;
#[path = "chrome/tabs.rs"]
mod tabs;
#[path = "chrome/ui.rs"]
mod ui;
