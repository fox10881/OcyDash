//! Usage history log — one CSV row per fresh sensor sample, decimated
//! to ~5s, into %APPDATA%\ocydash\logs\usage-YYYY-MM-DD.csv. Daily
//! files, 7-day retention.
//!
//! Marginal cost ≈ zero by design: every value written here is ALREADY
//! in memory for the LCD feed — this module only formats ~120 bytes
//! and issues one append syscall every 5s (~2MB/day of text; Windows
//! itself writes gigabytes daily). No buffering, no extra threads, no
//! extra sensor reads. Best-effort throughout: IO errors are reported
//! once and never affect the sensor loop.
//!
//! Only the headless service writes — the editor process runs its own
//! feed, so hooking there too would duplicate every row.

use crate::sensors::SysSample;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Fixed cadence — mining bursts / thermal events last minutes, so 5s
/// granularity is generous (17k rows ≈ 2MB per day).
const INTERVAL: Duration = Duration::from_secs(5);
/// Rolling retention — daily files make expiry a lexicographic
/// filename comparison (yyyy-mm-dd sorts as a string).
const KEEP_DAYS: i64 = 7;

const HEADER: &str = "timestamp,cpu_tctl_c,cpu_load_pct,cpu_power_w,cpu_clock_mhz,\
gpu_temp_c,gpu_load_pct,gpu_power_w,gpu_core_clock_mhz,gpu_mem_clock_mhz,\
gpu_fan_rpm,cpu_fan_rpm,pump_rpm,ram_used_gb,ram_load_pct,vram_used_gb,vram_load_pct\n";

pub struct UsageLog {
    /// None = disabled (APPDATA missing — a relative fallback would
    /// risk writing into the scheduler's cwd, e.g. system32)
    dir: Option<PathBuf>,
    file: Option<File>,
    /// yyyy-mm-dd of the open file — midnight rollover detection
    day: String,
    last: Instant,
    /// one-shot error reporting — a full disk must not spam sensors.log
    err_noted: bool,
}

impl UsageLog {
    pub fn new() -> Self {
        let dir = std::env::var("APPDATA")
            .ok()
            .map(|ap| PathBuf::from(ap).join("ocydash").join("logs"));
        if let Some(d) = &dir {
            let _ = fs::create_dir_all(d);
            prune(d);
        }
        Self {
            dir,
            file: None,
            day: String::new(),
            // prime elapsed so the first live sample writes immediately
            last: Instant::now() - INTERVAL,
            err_noted: false,
        }
    }

    /// Record a sample when the cadence is due. Alive-only: dead feeds
    /// write nothing, so a gap in the CSV is itself evidence of an
    /// outage window.
    pub fn write(&mut self, s: &SysSample) {
        if !s.alive || self.last.elapsed() < INTERVAL {
            return;
        }
        let Some(dir) = self.dir.clone() else { return };
        self.last = Instant::now();
        let now = chrono::Local::now();
        let day = now.format("%Y-%m-%d").to_string();
        if day != self.day || self.file.is_none() {
            self.file = open_daily(&dir, &day);
            if self.file.is_some() {
                self.err_noted = false;
                // day rolled over — expiry is due again
                prune(&dir);
            } else {
                self.note_err("cannot open daily csv");
                return;
            }
            self.day = day;
        }
        let row = format!(
            "{},{:.1},{:.1},{:.1},{:.0},{:.1},{:.1},{:.1},{:.0},{:.0},{:.0},{:.0},{:.0},{:.2},{:.1},{:.2},{:.1}\n",
            now.format("%Y-%m-%d %H:%M:%S"),
            s.cpu_tctl,
            s.cpu_load,
            s.cpu_power,
            s.cpu_clock,
            s.gpu_temp,
            s.gpu_load,
            s.gpu_power,
            s.gpu_core_clock,
            s.gpu_mem_clock,
            s.gpu_fan,
            s.cpu_fan,
            s.pump_fan,
            s.ram_used,
            s.ram_load,
            s.vram_used,
            s.vram_load,
        );
        if let Some(f) = self.file.as_mut()
            && f.write_all(row.as_bytes()).is_err()
        {
            self.note_err("write failed");
            self.file = None; // reopen on the next tick
        }
    }

    fn note_err(&mut self, msg: &str) {
        if !self.err_noted {
            self.err_noted = true;
            crate::sensors::slog(&format!("usage log: {msg}"));
        }
    }
}

/// Append-handle for `usage-<day>.csv`; writes the header when the
/// file is created empty.
fn open_daily(dir: &Path, day: &str) -> Option<File> {
    let path = dir.join(format!("usage-{day}.csv"));
    let needs_header = match fs::metadata(&path) {
        Ok(m) => m.len() == 0,
        Err(_) => true,
    };
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    if needs_header && f.write_all(HEADER.as_bytes()).is_err() {
        return None;
    }
    Some(f)
}

/// Delete usage-*.csv files whose date predates the retention window.
/// yyyy-mm-dd compares lexicographically — no date parsing needed.
fn prune(dir: &Path) {
    let cutoff = (chrono::Local::now() - chrono::Duration::days(KEEP_DAYS))
        .format("usage-%Y-%m-%d.csv")
        .to_string();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("usage-") && name.ends_with(".csv") && name < cutoff {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn date_strings_sort_lexicographically() {
        // the invariant prune() relies on
        assert!("usage-2026-12-22.csv" < "usage-2026-12-23.csv");
        assert!("usage-2026-12-31.csv" < "usage-2027-01-01.csv");
    }
}
