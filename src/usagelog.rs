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

use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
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

// ---------- history widgets / Usage page ----------

/// Column selectable by the history widgets and the Usage page.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HistoryMetric {
    CpuTemp,
    #[default]
    CpuLoad,
    CpuPower,
    CpuClock,
    GpuTemp,
    GpuLoad,
    GpuPower,
    GpuCoreClock,
    GpuMemClock,
    RamUsed,
    RamLoad,
    VramUsed,
    VramLoad,
}

impl HistoryMetric {
    pub const ALL: &'static [HistoryMetric] = &[
        Self::CpuLoad,
        Self::CpuTemp,
        Self::CpuPower,
        Self::CpuClock,
        Self::GpuLoad,
        Self::GpuTemp,
        Self::GpuPower,
        Self::GpuCoreClock,
        Self::GpuMemClock,
        Self::RamLoad,
        Self::RamUsed,
        Self::VramLoad,
        Self::VramUsed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CpuTemp => "CPU Temp",
            Self::CpuLoad => "CPU Load",
            Self::CpuPower => "CPU Power",
            Self::CpuClock => "CPU Clock",
            Self::GpuTemp => "GPU Temp",
            Self::GpuLoad => "GPU Load",
            Self::GpuPower => "GPU Power",
            Self::GpuCoreClock => "GPU Core Clock",
            Self::GpuMemClock => "GPU Mem Clock",
            Self::RamUsed => "RAM Used",
            Self::RamLoad => "RAM Load",
            Self::VramUsed => "VRAM Used",
            Self::VramLoad => "VRAM Load",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::CpuTemp | Self::GpuTemp => "°C",
            Self::CpuLoad | Self::GpuLoad | Self::RamLoad | Self::VramLoad => "%",
            Self::CpuPower | Self::GpuPower => " W",
            Self::CpuClock | Self::GpuCoreClock | Self::GpuMemClock => " MHz",
            Self::RamUsed | Self::VramUsed => " GB",
        }
    }

    /// Index into the 16 non-timestamp CSV columns.
    fn column(self) -> usize {
        match self {
            Self::CpuTemp => 0,
            Self::CpuLoad => 1,
            Self::CpuPower => 2,
            Self::CpuClock => 3,
            Self::GpuTemp => 4,
            Self::GpuLoad => 5,
            Self::GpuPower => 6,
            Self::GpuCoreClock => 7,
            Self::GpuMemClock => 8,
            Self::RamUsed => 12,
            Self::RamLoad => 13,
            Self::VramUsed => 14,
            Self::VramLoad => 15,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HistoryStats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub last: f64,
}

struct Cache {
    loaded: Instant,
    revision: u64,
    signature: u64,
    rows: Vec<(f64, [f64; 16])>,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(Cache {
            loaded: Instant::now() - Duration::from_secs(10),
            revision: 0,
            signature: 0,
            rows: Vec::new(),
        })
    })
}

fn log_dir() -> Option<PathBuf> {
    std::env::var("APPDATA")
        .ok()
        .map(|ap| PathBuf::from(ap).join("ocydash").join("logs"))
}

fn load_rows(dir: &Path, now_ts: f64) -> Vec<(f64, [f64; 16])> {
    let cutoff = now_ts - 25.0 * 3600.0;
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("usage-") && name.ends_with(".csv")).then(|| (name, e.path()))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    // Only the last two daily files can overlap a 24h window.
    let skip = files.len().saturating_sub(2);
    let mut rows = Vec::new();
    for (_, path) in files.into_iter().skip(skip) {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines().skip(1) {
            let mut it = line.split(',');
            let Some(ts_s) = it.next() else { continue };
            let Some(ts) = chrono::NaiveDateTime::parse_from_str(ts_s, "%Y-%m-%d %H:%M:%S")
                .ok()
                .and_then(|ndt| ndt.and_local_timezone(chrono::Local).single())
                .map(|dt| dt.timestamp() as f64 + f64::from(dt.timestamp_subsec_millis()) / 1000.0)
            else {
                continue;
            };
            if ts < cutoff {
                continue;
            }
            let mut vals = [0f64; 16];
            let mut ok = true;
            for slot in &mut vals {
                let Some(raw) = it.next() else {
                    ok = false;
                    break;
                };
                match raw.parse::<f64>() {
                    Ok(v) if v.is_finite() => *slot = v,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                rows.push((ts, vals));
            }
        }
    }
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    rows
}

/// Reload the CSV cache when it is older than ~5s. Returns true when the
/// data changed (used by the editor to know it must repaint).
pub fn maybe_refresh() -> bool {
    let mut c = cache().lock().unwrap();
    if c.loaded.elapsed() < Duration::from_secs(5) && (c.revision > 0 || c.loaded.elapsed() < Duration::from_secs(2)) {
        return false;
    }
    c.loaded = Instant::now();
    let now = chrono::Local::now();
    let now_ts = now.timestamp_millis() as f64 / 1000.0;
    let rows = log_dir()
        .map(|d| load_rows(&d, now_ts))
        .unwrap_or_default();
    let mut h = DefaultHasher::new();
    rows.len().hash(&mut h);
    if let Some(first) = rows.first() {
        first.0.to_bits().hash(&mut h);
    }
    if let Some(last) = rows.last() {
        last.0.to_bits().hash(&mut h);
        for v in last.1 {
            v.to_bits().hash(&mut h);
        }
    }
    let sig = h.finish();
    let changed = sig != c.signature || (c.revision == 0 && !rows.is_empty());
    c.rows = rows;
    c.signature = sig;
    if changed {
        c.revision = c.revision.wrapping_add(1);
    }
    changed
}

pub fn revision() -> u64 {
    maybe_refresh();
    cache().lock().unwrap().revision
}

/// (unix timestamp, value) points for the last `minutes` minutes.
pub fn history_series(metric: HistoryMetric, minutes: u32) -> Vec<(f64, f64)> {
    maybe_refresh();
    let now = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
    let cutoff = now - f64::from(minutes.max(1)) * 60.0;
    let c = cache().lock().unwrap();
    c.rows
        .iter()
        .filter(|(ts, _)| *ts >= cutoff && *ts <= now + 5.0)
        .map(|(ts, vals)| (*ts, vals[metric.column()]))
        .collect()
}

pub fn history_stats(metric: HistoryMetric, minutes: u32) -> HistoryStats {
    let pts = history_series(metric, minutes);
    if pts.is_empty() {
        return HistoryStats::default();
    }
    let mut sum = 0.0;
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    for (_, v) in &pts {
        sum += *v;
        min = min.min(*v);
        max = max.max(*v);
    }
    HistoryStats {
        count: pts.len(),
        min,
        max,
        avg: sum / pts.len() as f64,
        last: pts.last().unwrap().1,
    }
}

/// Merge every `usage-*.csv` into a single CSV at `dest`.
/// Returns the number of data rows written.
pub fn export_csv(dest: &Path) -> std::io::Result<usize> {
    let mut out = File::create(dest)?;
    out.write_all(HEADER.as_bytes())?;
    let Some(dir) = log_dir() else {
        return Ok(0);
    };
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (name.starts_with("usage-") && name.ends_with(".csv")).then(|| (name, e.path()))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut rows = 0usize;
    for (_, path) in files {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("timestamp,") {
                continue;
            }
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
            rows += 1;
        }
    }
    Ok(rows)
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
