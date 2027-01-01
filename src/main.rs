// Release builds are window-subsystem: no console window for the tray
// service or the editor. Debug builds keep the console for log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! OcyDash — tray/headless service + on-demand egui editor driving the
//! Sigma PRO L24 LCD.
//!
//! Modes:
//!   ocydash.exe            → headless: tray icon + render/sensor/
//!                            serial threads (~27MB RSS, no GUI libs)
//!   ocydash.exe --editor   → eframe layout editor (spawned by the
//!                            tray; edits the theme JSON that the
//!                            headless loop hot-reloads)
//!   [--port COMx]          → override device port (headless)
//!
//! The eframe editor never touches COM3 — the headless process owns the
//! port exclusively, so closing the editor frees all GUI memory while
//! streaming continues uninterrupted.

mod app;
mod background;
mod deps;
mod device_cmd;
mod display;
mod editor_style;
mod gallery;
mod headless;
mod hwinfo;
mod i18n;
mod icon;
mod job;
mod pack;
mod presets;
mod protocol;
mod pulse;
mod render;
mod sensors;
mod startup;
mod sysctx;
mod theme;
mod usagelog;
mod vram;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

fn main() -> eframe::Result<()> {
    if let Err(e) = render::skins::install() {
        eprintln!("Sensor themes: {e}");
    }
    if std::env::args().any(|a| a == "--init-sensor-themes") {
        return Ok(());
    }
    if std::env::args().any(|a| a == "--editor" || a == "--edit") {
        return run_editor();
    }
    // headless only: we're elevated here — kill older ocydash instances
    // (they'd hold the single-instance mutex and a stale helper) plus
    // helper-class processes parked on the single-client HWiNFO driver.
    // The editor deliberately skips this — it must never kill the
    // running headless service.
    sensors::startup_cleanup();
    let code = headless::run_headless(parse_port_arg());
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

fn run_editor() -> eframe::Result<()> {
    if !editor_single_instance() {
        return Ok(());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let feed = sensors::start_feed(stop.clone());
    let prefs = device_cmd::load_prefs();
    i18n::set_lang(i18n::Lang::from_code(&prefs.lang));

    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("OcyDash — Editor")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 600.0])
            .with_icon(eframe::egui::IconData {
                rgba: icon::disc_rgba(64),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "OcyDash — Editor",
        opts,
        Box::new(move |cc| {
            // no EngineHandle — the editor only edits/saves the theme JSON;
            // the headless service owns COM3 and hot-reloads it
            Ok(Box::new(app::EditorApp::new(cc, feed, None, stop)))
        }),
    )
}

/// Only one editor instance at a time: named mutex, and if it is already
/// held we raise the existing "OcyDash — Editor" window and exit quietly.
fn editor_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    // Global\ — un-squattable by non-admin processes (needs
    // SeCreateGlobalPrivilege); also matches the headless mutex scope
    // across Task-Scheduler vs interactive sessions.
    let name: Vec<u16> = "Global\\OcyDashEditor\0".encode_utf16().collect();
    let h = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
    if h.is_null() {
        return true; // lock failed — don't block the user
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let title: Vec<u16> = "OcyDash — Editor\0".encode_utf16().collect();
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        unsafe { CloseHandle(h) };
        return false;
    }
    let _ = h; // intentionally never CloseHandle — mutex held until exit
    true
}

fn parse_port_arg() -> Option<String> {
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--port" {
            return it.next();
        }
        if let Some(p) = a.strip_prefix("--port=") {
            return Some(p.to_string());
        }
    }
    None
}
