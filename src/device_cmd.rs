//! File-based IPC between the editor and the headless service for device
//! commands, the one-shot test frame and the service heartbeat.
//!
//! Editor never opens COM3. It writes:
//!   %APPDATA%\ocydash\device.json        persisted device settings
//!   %APPDATA%\ocydash\_device_cmd.json   immediate command batch
//!   %APPDATA%\ocydash\_testframe.jpg     one test frame for the LCD
//! The headless service: applies persisted settings on every connect,
//! drains `_device_cmd.json` (fresh, increasing nonce), and forwards a
//! changed `_testframe.jpg` once to the serial engine.

use crate::protocol::{
    KEY_MOTION_BEFORE_OFF, KEY_MOTION_TIMEOUT, KEY_RT_PLAY_TIMEOUT, KEY_SET_LIGHT,
};
use crate::theme::write_document;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub const MAX_TEST_FRAME: usize = crate::protocol::JPEG_MAX_KB * 8 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceSettings {
    /// Panel backlight brightness 0..=100 (key 0x03).
    #[serde(default = "d_brightness")]
    pub brightness: u8,
    /// Turn panel off after motion inactivity (key 0x14, [enabled, seconds]).
    #[serde(default = "d_true")]
    pub motion_off_enabled: bool,
    #[serde(default = "d_motion")]
    pub motion_off_seconds: u8,
    /// Headless live-timeout (key 0x15, [enabled, seconds]).
    #[serde(default = "d_true")]
    pub motion_timeout_enabled: bool,
    #[serde(default = "d_motion")]
    pub motion_timeout_seconds: u8,
    /// Real-time play timeout (key 0x26, [seconds]).
    #[serde(default = "d_rt")]
    pub rt_play_timeout: u8,
    /// Rotation motor state (key 0x25, [0/1]) — explicit action only.
    #[serde(default)]
    pub motor_on: bool,
}

fn d_brightness() -> u8 {
    80
}
fn d_true() -> bool {
    true
}
fn d_motion() -> u8 {
    250
}
fn d_rt() -> u8 {
    5
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            brightness: d_brightness(),
            motion_off_enabled: true,
            motion_off_seconds: d_motion(),
            motion_timeout_enabled: true,
            motion_timeout_seconds: d_motion(),
            rt_play_timeout: d_rt(),
            motor_on: false,
        }
    }
}

impl DeviceSettings {
    /// Sanitize ranges before building wire payloads.
    pub fn normalized(mut self) -> Self {
        self.brightness = self.brightness.min(100);
        self.motion_off_seconds = self.motion_off_seconds.clamp(1, 255);
        self.motion_timeout_seconds = self.motion_timeout_seconds.clamp(1, 255);
        self.rt_play_timeout = self.rt_play_timeout.clamp(1, 60);
        self
    }
    pub fn commands(&self) -> Vec<WireCmd> {
        let s = self.clone().normalized();
        vec![
            WireCmd {
                key: KEY_SET_LIGHT,
                value: vec![s.brightness],
            },
            WireCmd {
                key: KEY_MOTION_BEFORE_OFF,
                value: vec![u8::from(s.motion_off_enabled), s.motion_off_seconds],
            },
            WireCmd {
                key: KEY_MOTION_TIMEOUT,
                value: vec![u8::from(s.motion_timeout_enabled), s.motion_timeout_seconds],
            },
            WireCmd {
                key: KEY_RT_PLAY_TIMEOUT,
                value: vec![s.rt_play_timeout],
            },
        ]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WireCmd {
    pub key: u8,
    pub value: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CommandBatch {
    nonce: u64,
    commands: Vec<WireCmd>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct UiPrefs {
    #[serde(default)]
    pub lang: String,
    #[serde(default)]
    pub snap: bool,
}

pub fn config_dir() -> Option<PathBuf> {
    let base = std::env::var("APPDATA").ok()?;
    let dir = PathBuf::from(base).join("ocydash");
    let _ = fs::create_dir_all(&dir);
    Some(dir)
}

fn config_file(name: &str) -> Option<PathBuf> {
    config_dir().map(|d| d.join(name))
}

pub fn load_settings() -> DeviceSettings {
    let Some(p) = config_file("device.json") else {
        return DeviceSettings::default();
    };
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<DeviceSettings>(&s).ok())
        .map(DeviceSettings::normalized)
        .unwrap_or_default()
}

pub fn save_settings(s: &DeviceSettings) -> std::io::Result<()> {
    let p = config_file("device.json").ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA unavailable")
    })?;
    let json = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
    write_document(&p, &json)
}

/// Queue a batch of raw commands for the running service. The nonce is
/// wall-clock milliseconds so the headless service only executes each batch
/// once and ignores stale files left over from before it started.
pub fn request_commands(commands: &[WireCmd]) -> std::io::Result<u64> {
    let nonce = chrono::Local::now().timestamp_millis().max(1) as u64;
    let batch = CommandBatch {
        nonce,
        commands: commands.to_vec(),
    };
    let p = config_file("_device_cmd.json").ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA unavailable")
    })?;
    let json = serde_json::to_vec(&batch).map_err(std::io::Error::other)?;
    write_document(&p, &json)?;
    Ok(nonce)
}

pub fn current_nonce() -> u64 {
    config_file("_device_cmd.json")
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<CommandBatch>(&s).ok())
        .map(|b| b.nonce)
        .unwrap_or(0)
}

/// Headless-side polling: returns commands from a newer, fresh batch.
pub fn poll_commands(last_nonce: &mut u64) -> Vec<WireCmd> {
    let Some(p) = config_file("_device_cmd.json") else {
        return Vec::new();
    };
    let fresh = fs::metadata(&p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|e| e < Duration::from_secs(15));
    if !fresh {
        return Vec::new();
    }
    let Some(batch) = fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<CommandBatch>(&s).ok())
    else {
        return Vec::new();
    };
    if batch.nonce <= *last_nonce {
        return Vec::new();
    }
    *last_nonce = batch.nonce;
    batch.commands
}

pub fn load_prefs() -> UiPrefs {
    config_file("ui.json")
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<UiPrefs>(&s).ok())
        .unwrap_or_default()
}

pub fn save_prefs(p: &UiPrefs) {
    if let Some(path) = config_file("ui.json")
        && let Ok(json) = serde_json::to_vec_pretty(p)
    {
        let _ = write_document(&path, &json);
    }
}

// ---------- service heartbeat ----------

pub fn write_heartbeat() {
    if let Some(p) = config_file("_service.json") {
        let json = format!(
            "{{\"pid\":{},\"t\":{}}}",
            std::process::id(),
            chrono::Local::now().timestamp_millis()
        );
        let _ = write_document(&p, json.as_bytes());
    }
}

pub fn clear_heartbeat() {
    if let Some(p) = config_file("_service.json") {
        let _ = fs::remove_file(p);
    }
}

/// Editor-side check: service heartbeat younger than 4 seconds?
pub fn service_alive() -> bool {
    config_file("_service.json")
        .and_then(|p| fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|e| e < Duration::from_secs(4))
}

// ---------- test frame channel ----------

pub fn write_test_frame(jpeg: &[u8]) -> std::io::Result<()> {
    if jpeg.len() > MAX_TEST_FRAME {
        return Err(std::io::Error::other("test frame too large"));
    }
    let p = config_file("_testframe.jpg").ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "APPDATA unavailable")
    })?;
    write_document(&p, jpeg)
}

pub fn test_frame_mtime() -> Option<SystemTime> {
    config_file("_testframe.jpg")
        .and_then(|p| fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
}

/// Headless-side: read a newly written test frame once.
pub fn poll_test_frame(last_mtime: &mut Option<SystemTime>) -> Option<Vec<u8>> {
    let p = config_file("_testframe.jpg")?;
    let meta = fs::metadata(&p).ok()?;
    let mtime = meta.modified().ok()?;
    if last_mtime.is_some_and(|old| old >= mtime) {
        return None;
    }
    *last_mtime = Some(mtime);
    if meta.len() as usize > MAX_TEST_FRAME {
        return None;
    }
    let bytes = fs::read(&p).ok()?;
    // sanity: JPEG SOI marker and non-trivial payload
    if bytes.len() < 64 || bytes[..2] != [0xFF, 0xD8] {
        return None;
    }
    Some(bytes)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_commands_use_verified_payloads() {
        let s = DeviceSettings::default();
        let cmds = s.commands();
        assert_eq!(cmds[0], WireCmd { key: 0x03, value: vec![80] });
        assert_eq!(cmds[1], WireCmd { key: 0x14, value: vec![1, 250] });
        assert_eq!(cmds[2], WireCmd { key: 0x15, value: vec![1, 250] });
        assert_eq!(cmds[3], WireCmd { key: 0x26, value: vec![5] });
        let s = DeviceSettings {
            brightness: 255,
            motion_off_enabled: false,
            motion_off_seconds: 0,
            rt_play_timeout: 99,
            ..Default::default()
        }
        .normalized();
        let c = s.commands();
        assert_eq!(c[0].value, vec![100]);
        assert_eq!(c[1].value, vec![0, 1]);
        assert_eq!(c[3].value, vec![60]);
    }

    #[test]
    fn settings_json_defaults_are_backwards_compatible() {
        let s: DeviceSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, DeviceSettings::default());
        let s2: DeviceSettings =
            serde_json::from_str(r#"{"brightness":55,"motor_on":true}"#).unwrap();
        assert_eq!(s2.brightness, 55);
        assert!(s2.motor_on);
        assert_eq!(s2.motion_off_seconds, 250);
    }
}
