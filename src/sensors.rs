//! CPU sensor feed via the official `SystemInfos.exe` helper (HWiNFO64.dll).
//!
//! The helper writes %TEMP%\<name>.bin = [u32 LE json_len][utf8 JSON]
//! containing `cpuLayout.temperature_list[]` with direct Tctl/Tdie values.
//! NOTE: the helper uses a memory-mapped file — contents update in real
//! time while the file mtime stays frozen, so aliveness is detected by
//! watching the embedded `systemTime`/`pid` fields, never the mtime.
//!
//! We reuse any live writer (e.g. while the official app runs) and only
//! spawn a new helper when no live feed exists.

use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Vendor install of the helper — dev/legacy fallback when our bundled
/// copy (installed as <exe>\SystemInfos\SystemInfos.exe) is absent.
const HELPER_DIR: &str =
    r"C:\Program Files\Ocypus Display\resources\main\SDK\VC#\SystemInfos\vs2008\bin\x64\Release";
const HELPER_EXE: &str = "SystemInfos.exe";
const OUR_NAME: &str = "OcypusRust";
/// The only feed filename we ever adopt — matches `{OUR_NAME}.bin`.
/// Foreign `Ocypus*.bin` writers (official app, probes) are ignored so a
/// planted same-user fake can't impersonate a sensor source.
const OUR_BIN: &str = "OcypusRust.bin";
/// Feed is dead when its content hash stays static this long.
const STALE_AFTER: Duration = Duration::from_secs(5);
/// A spawned helper is untouchable for this long — covers HWiNFO
/// kernel-driver init (the first write can lag 30s+ on a cold load)
/// AND caps respawn frequency. Killing it earlier is exactly the
/// write-once-then-die loop the watchdog produced in production.
const SPAWN_GRACE: Duration = Duration::from_secs(40);

#[derive(Debug, Default, Clone)]
pub struct SysSample {
    /// false = feed disconnected → UI renders "---" rather than frozen
    /// numbers. Only `extract()` (a fresh parse) sets this true.
    pub alive: bool,
    /// CPU (Tctl/Tdie) °C
    pub cpu_tctl: f64,
    /// CPU Die average °C
    pub cpu_die: f64,
    /// CPU utilization % (0-100)
    pub cpu_load: f64,
    /// CPU package power W
    pub cpu_power: f64,
    /// CPU CCD1 °C
    pub cpu_ccd1: f64,
    /// GPU temp °C
    pub gpu_temp: f64,
    /// GPU utilization %
    pub gpu_load: f64,
    // A missing/invalid value must not satisfy a smart-page exit threshold.
    pub load_valid: [bool; 2],
    /// GPU power W
    pub gpu_power: f64,
    /// Motherboard CPU-fan header RPM
    pub cpu_fan: f64,
    /// Pump RPM (best-effort: "pump"/"system"/fastest non-CPU mb header)
    pub pump_fan: f64,
    /// GPU Fan1 RPM
    pub gpu_fan: f64,
    /// e.g. "AMD Ryzen 7 9800X3D"
    pub cpu_name: String,
    /// e.g. "NVIDIA GeForce RTX 5070 Ti"
    pub gpu_name: String,
    /// RAM total GB
    pub ram_total: f64,
    /// RAM used GB
    pub ram_used: f64,
    /// RAM free GB
    pub ram_free: f64,
    /// RAM utilization %
    pub ram_load: f64,
    /// VRAM used GB (DXGI/PDH — Task Manager's exact "dedicated" number)
    pub vram_used: f64,
    /// VRAM total GB (static hardware size of the discrete adapter)
    pub vram_total: f64,
    /// VRAM utilization % — derived: used/total*100
    pub vram_load: f64,
    /// CPU clock MHz (auto-pick — see extract(); overrides via CpuClock)
    pub cpu_clock: f64,
    /// GPU core clock MHz
    pub gpu_core_clock: f64,
    /// GPU memory clock MHz
    pub gpu_mem_clock: f64,

    // Full reported lists per category — (display name, value) pairs.
    // Widgets use these for the manual sensor override (sensor_idx);
    // index 0 = the automatic pick above, n>0 = entry n-1 here.
    // Arc-wrapped so SysSample::clone() (feed.latest() per call) stays
    // a handful of refcount bumps, not ~150 String allocations.
    pub cpu_temps: Arc<Vec<(String, f64)>>,
    pub cpu_loads: Arc<Vec<(String, f64)>>,
    pub cpu_powers: Arc<Vec<(String, f64)>>,
    pub cpu_fans: Arc<Vec<(String, f64)>>,
    pub gpu_temps: Arc<Vec<(String, f64)>>,
    pub gpu_loads: Arc<Vec<(String, f64)>>,
    pub gpu_powers: Arc<Vec<(String, f64)>>,
    pub gpu_fans: Arc<Vec<(String, f64)>>,
    pub ram_loads: Arc<Vec<(String, f64)>>,
    pub cpu_clocks: Arc<Vec<(String, f64)>>,
    pub gpu_clocks: Arc<Vec<(String, f64)>>,
}

/// Sensor categories a widget can draw from (drives the Inspector dropdown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SensorCat {
    CpuTemp,
    CpuLoad,
    CpuPower,
    CpuFan,
    GpuTemp,
    GpuLoad,
    GpuPower,
    GpuFan,
    RamLoad,
    CpuClock,
    GpuClock,
}

impl SysSample {
    pub fn smart_loads(&self) -> [Option<f64>; 2] {
        [
            (self.alive && self.load_valid[0]).then_some(self.cpu_load),
            (self.alive && self.load_valid[1]).then_some(self.gpu_load),
        ]
    }
    /// (name, value) entries available for a category.
    pub fn sensor_list(&self, cat: SensorCat) -> &[(String, f64)] {
        match cat {
            SensorCat::CpuTemp => &self.cpu_temps,
            SensorCat::CpuLoad => &self.cpu_loads,
            SensorCat::CpuPower => &self.cpu_powers,
            SensorCat::CpuFan => &self.cpu_fans,
            SensorCat::GpuTemp => &self.gpu_temps,
            SensorCat::GpuLoad => &self.gpu_loads,
            SensorCat::GpuPower => &self.gpu_powers,
            SensorCat::GpuFan => &self.gpu_fans,
            SensorCat::RamLoad => &self.ram_loads,
            SensorCat::CpuClock => &self.cpu_clocks,
            SensorCat::GpuClock => &self.gpu_clocks,
        }
    }

    /// Resolve a widget's sensor_idx: 0 → the automatic `auto` value,
    /// n>0 → list entry n-1 (falling back to `auto` when out of range).
    pub fn override_value(&self, cat: SensorCat, idx: usize, auto: f64) -> f64 {
        if idx == 0 {
            return auto;
        }
        self.sensor_list(cat)
            .get(idx - 1)
            .map(|e| e.1)
            .unwrap_or(auto)
    }
}

#[derive(Deserialize)]
struct BinFile {
    #[serde(rename = "cpuLayout", default)]
    cpu: Layout,
    #[serde(rename = "graphics", default)]
    gpu: Layout,
    #[serde(rename = "memLayout", default)]
    mem: MemLayout,
    #[serde(rename = "systemTime", default)]
    system_time: String,
}

/// memLayout has GB values as direct fields (not sensor lists).
#[derive(Deserialize, Default)]
struct MemLayout {
    #[serde(default)]
    used: f64,
    #[serde(default)]
    total: f64,
    #[serde(default)]
    free: f64,
    #[serde(default)]
    utilization_list: Vec<SensorEntry>,
}

#[derive(Deserialize, Default)]
struct Layout {
    #[serde(default)]
    temperature_list: Vec<SensorEntry>,
    #[serde(default)]
    utilization_list: Vec<SensorEntry>,
    #[serde(rename = "powerDraw_list", default)]
    power_draw_list: Vec<SensorEntry>,
    #[serde(rename = "fanSpeed_list", default)]
    fan_speed_list: Vec<SensorEntry>,
    #[serde(default)]
    clock_list: Vec<SensorEntry>,
    #[serde(default)]
    name_list: Vec<SensorEntry>,
}

#[derive(Deserialize)]
struct SensorEntry {
    #[serde(default)]
    sensorname: String,
    /// Numeric for sensors, a string for name_list entries — must stay
    /// untyped or one bad entry kills the whole bin parse.
    #[serde(default)]
    value: serde_json::Value,
    #[serde(default)]
    checked: bool,
}

/// numeric value of an entry (handles "46.6" strings too)
fn num(v: &serde_json::Value) -> f64 {
    numeric(v).unwrap_or_default()
}

fn numeric(v: &serde_json::Value) -> Option<f64> {
    match v {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// display string of an entry (name_list keeps the name in `value`)
fn text_of(e: &SensorEntry) -> String {
    match &e.value {
        serde_json::Value::String(s) => s.clone(),
        _ => e.sensorname.clone(),
    }
}

pub struct SensorFeed {
    bin_path: PathBuf,
    last_hash: u64,
    last_sample: SysSample,
    last_change: Instant,
    /// last kill+respawn attempt — respawns are silent now that ocydash
    /// runs elevated, so a hung helper is recovered, not tolerated
    last_spawn: Option<Instant>,
    /// true only while fresh parses keep arriving — a static bin or a
    /// missing writer flips it and the UI drops to "---"
    alive: bool,
    /// true when THIS process holds Local\OcyDashSensorWriter — only the
    /// holder may kill/spawn the shared helper (see claim_writer)
    writer: bool,
    /// first-writer-claim purge already ran (kills helpers + wipes stale
    /// bins) — once per process, then normal recovery takes over
    purged: bool,
    /// a valid bin parse already landed — the NEXT distinct content
    /// proves a live writer and may publish. Guards the stale-bin flash:
    /// a leftover OcypusRust.bin parses identically forever, and without
    /// a baseline there's no way to tell it apart from a real writer
    seeded: bool,
    /// our spawned helper produced at least one successful parse —
    /// a respawn chain of pure non-writers means a deeper wedge
    /// (post-S3 driver state) and triggers the device-stack escalation
    spawn_produced_write: bool,
    /// consecutive spawns that never wrote a byte — at 2 we escalate:
    /// restart GPU device stacks + the HWiNFO driver, then respawn
    stall_strikes: u32,
    /// escalation already ran for THIS dead period — re-armed when the
    /// feed next goes live, so a kernel-wedged system doesn't get
    /// hammered with device restarts every ~50s forever
    escalated: bool,
    /// logged "reader mode" once — avoids spamming sensors.log
    reader_logged: bool,
    child: Option<Child>,
    /// native HWiNFO64.dll producer — replaces SystemInfos.exe entirely:
    /// we write OcypusRust.bin ourselves and readers adopt it identically
    native: Option<crate::hwinfo::Hwinfo>,
    /// native init attempted once per process — failure falls back to
    /// the helper path below (cleared if a live native feed dies later)
    native_tried: bool,
    /// ~1s cadence for native bin writes (systemTime changes every write
    /// → hash changes → poll publishes through the normal path)
    last_native_write: Instant,
}

impl SensorFeed {
    pub fn new() -> Self {
        Self {
            bin_path: bin_path(OUR_NAME),
            last_hash: 0,
            last_sample: SysSample::default(),
            last_change: Instant::now(),
            last_spawn: None,
            alive: false,
            writer: false,
            purged: false,
            seeded: false,
            spawn_produced_write: false,
            stall_strikes: 0,
            escalated: false,
            reader_logged: false,
            child: None,
            native: None,
            native_tried: false,
            last_native_write: Instant::now(),
        }
    }

    /// false while the feed is stale/missing — drives the "---" state
    pub fn alive(&self) -> bool {
        self.alive
    }

    /// Pick the best live feed (prefer our own writer, else any other
    /// live Ocypus*.bin writer); when nothing is alive, kill every stale
    /// SystemInfos.exe for a clean slate and respawn ours — heartbeat
    /// recovery is silent now that ocydash runs elevated.
    pub fn ensure(&mut self) {
        for p in bin_candidates() {
            if bin_alive(&p) {
                slog(&format!("live feed: {}", p.display()));
                self.bin_path = p;
                self.last_change = Instant::now();
                self.alive = true;
                // bin_alive() watched systemTime advance — content change
                // already proven, so the next parse may publish directly
                self.seeded = true;
                self.note_live();
                return;
            }
        }
        self.alive = false;
        self.recover();
    }

    /// Called whenever the feed proves live again — resets the stall
    /// bookkeeping so a FUTURE dead period may escalate once more.
    fn note_live(&mut self) {
        self.stall_strikes = 0;
        self.escalated = false;
    }

    /// Kill orphaned/zombie helpers holding a bin, then respawn ours —
    /// but ONLY in the process holding the writer mutex. Headless and
    /// the editor each run a feed; without arbitration their
    /// `taskkill /IM` calls murdered each other's helper every few
    /// seconds — the actual cause of "values load once then freeze".
    fn recover(&mut self) {
        if !self.is_writer() {
            return;
        }
        // a just-spawned helper is still initializing (kernel driver
        // load) — never kill during the grace window
        if self.in_spawn_grace() {
            return;
        }
        // kill FIRST: a live client pins the driver service in
        // STOP_PENDING, so the strike-count + escalation must come
        // after the field is dead
        let had_spawn = self.child.is_some();
        self.last_spawn = Some(Instant::now());
        slog("no live feed — killing stale helpers, respawning");
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
        }
        kill_helpers();
        // give the killed helper a beat to release the single-client
        // HWiNFO driver — respawning into a still-held slot is what
        // parked every helper in GPU enumeration writing zero-bins
        std::thread::sleep(Duration::from_millis(1500));
        // our last spawn produced zero bytes — the helper parked in
        // enumeration (post-S3 device/driver wedge). Two strikes →
        // escalate once: restart the GPU stacks + HWiNFO driver, then
        // respawn into a reset field.
        if had_spawn && !self.spawn_produced_write {
            self.stall_strikes += 1;
            if self.stall_strikes >= 2 && !self.escalated {
                self.escalated = true;
                self.stall_strikes = 0;
                escalate_recovery();
            }
        }
        self.spawn_produced_write = false;
        // drop the stale bin so the fresh writer's first parse can't
        // flash dead values onto the panel
        let _ = fs::remove_file(bin_path(OUR_NAME));
        // NATIVE FIRST — the vendor's .NET wrapper deadlocks inside its
        // own init on this hardware (silent retry → Sleep(-1)), while
        // calling HWiNFO64.dll ordinals directly works deterministically.
        // One attempt per process; failure falls through to the helper.
        if !self.native_tried {
            self.native_tried = true;
            match crate::hwinfo::Hwinfo::init() {
                Ok(h) => {
                    slog("native HWiNFO telemetry online — helper bypassed");
                    self.native = Some(h);
                    self.bin_path = bin_path(OUR_NAME);
                    self.alive = true;
                    self.seeded = true; // our own writes are fresh content
                    // force the first bin write on the very next poll
                    self.last_native_write = Instant::now() - Duration::from_secs(2);
                    self.last_change = Instant::now();
                    self.note_live();
                    return;
                }
                Err(e) => slog(&format!(
                    "native hwinfo init failed ({e}) — helper fallback"
                )),
            }
        }
        self.spawn();
        // repoint at our own bin — we may have adopted another writer earlier
        self.bin_path = bin_path(OUR_NAME);
    }

    /// Claim the global writer role once, then keep retrying while a
    /// reader — the owner hands it over on exit (WAIT_ABANDONED).
    fn is_writer(&mut self) -> bool {
        if !self.writer {
            self.writer = claim_writer();
            if self.writer {
                slog("claimed sensor-writer role");
                if !self.purged {
                    self.purged = true;
                    purge_field();
                }
            } else if !self.reader_logged {
                self.reader_logged = true;
                slog("reader mode — another OcyDash process owns the helper");
            }
        }
        self.writer
    }

    /// True while a spawned helper is still inside its warm-up window —
    /// staleness detected during this period means "still initializing",
    /// never "kill it".
    fn in_spawn_grace(&self) -> bool {
        self.last_spawn
            .map(|t| t.elapsed() < SPAWN_GRACE)
            .unwrap_or(false)
    }

    fn spawn(&mut self) {
        let Some(exe) = helper_path() else {
            slog(&format!(
                "{HELPER_EXE} not found in any layout (bundled/dev/vendor)"
            ));
            return;
        };
        let dir = exe
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        // pin the child's TEMP/TMP to the interactive user's temp — under
        // Task Scheduler or other non-interactive contexts our own TEMP
        // can point at a system dir, and the helper would drop its bin
        // somewhere we can't reliably read
        let temp = user_temp();
        match Command::new(&exe)
            .args([OUR_NAME, "1800", "0"])
            .current_dir(&dir)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            // the helper spams Console.WriteLine during PCI/GPU enum —
            // with no console attached those writes must go to NUL or a
            // full pipe buffer would deadlock it mid-enumeration
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // SystemInfos.exe is console-subsystem — never show its window
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(c) => {
                slog(&format!(
                    "spawned {} pid={} cwd={}",
                    exe.display(),
                    c.id(),
                    dir.display()
                ));
                crate::job::protect(c.id()); // reap even on taskkill /F
                self.child = Some(c);
            }
            Err(e) => {
                // ERROR_ELEVATION_REQUIRED (740): the exe manifest demands
                // admin. Delegate to `Start-Process` — the UAC prompt is
                // raised automatically by the exe's manifest. No wait.
                slog(&format!(
                    "normal spawn failed ({e}); elevating via Start-Process"
                ));
                let ps = format!(
                    "$env:TEMP='{}'; $env:TMP='{}'; Start-Process -FilePath '{}' -ArgumentList '{}','1800','0' -WorkingDirectory '{}' -WindowStyle Hidden",
                    crate::deps::ps_quote(&temp.display().to_string()),
                    crate::deps::ps_quote(&temp.display().to_string()),
                    crate::deps::ps_quote(&exe.display().to_string()),
                    OUR_NAME,
                    crate::deps::ps_quote(&dir.display().to_string())
                );
                match Command::new(crate::deps::system32(
                    r"WindowsPowerShell\v1.0\powershell.exe",
                ))
                .args(["-NoProfile", "-Command", &ps])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                .spawn()
                {
                    Ok(_) => slog("elevated spawn requested (UAC may appear)"),
                    Err(e2) => slog(&format!("elevated spawn failed: {e2}")),
                }
            }
        }
    }

    /// Poll the bin file; returns Some(sample) only when content changed.
    pub fn poll(&mut self) -> Option<SysSample> {
        // native producer: refresh OUR bin ~1.4s and publish the parsed
        // sample DIRECTLY — never re-reads the %TEMP% file it just wrote
        // (a same-user non-admin process could tamper/replace it). The
        // file is still emitted for external readers.
        if let Some(hw) = self.native.as_mut() {
            if self.last_native_write.elapsed() >= Duration::from_millis(1400) {
                self.last_native_write = Instant::now();
                let rs = hw.collect();
                if rs.is_empty() {
                    slog("native feed returned nothing — dropping, helper fallback");
                    self.native = None;
                    self.native_tried = false; // allow re-init next recovery
                    self.alive = false;
                    return None;
                }
                if let Some(s) = write_native_bin(rs, &self.bin_path) {
                    self.last_sample = s.clone();
                    self.last_change = Instant::now();
                    self.seeded = true;
                    self.alive = true;
                    self.note_live();
                    return Some(s);
                }
            }
            // between publishes the owner is self-sufficient — don't fall
            // through to the file path at all
            return None;
        }
        // real bins are a fixed 64KiB mmap — check the SIZE METADATA
        // before reading so a planted multi-GB fake never allocates
        let too_big = fs::metadata(&self.bin_path)
            .map(|m| m.len() > 128 * 1024)
            .unwrap_or(false);
        let raw = if too_big {
            None
        } else {
            fs::read(&self.bin_path).ok()
        };
        let raw = match raw {
            Some(r) if r.len() >= 4 && r.len() <= 128 * 1024 => r,
            _ => {
                // file missing entirely -> feed dead; rescan/adopt at
                // most every 2s (last_change doubles as the ensure clock
                // here — nothing else updates it while the file is gone)
                self.alive = false;
                if self.last_change.elapsed() > Duration::from_secs(2) {
                    self.ensure();
                    self.last_change = Instant::now();
                }
                return None;
            }
        };
        let h = hash(&raw);
        if h == self.last_hash {
            if self.last_change.elapsed() > STALE_AFTER {
                // static content — dead marker for the UI either way,
                // but only hunt for a new writer outside the warm-up
                // grace (a just-spawned helper is still initializing)
                self.alive = false;
                if !self.in_spawn_grace() {
                    self.ensure();
                }
                self.last_change = Instant::now();
            }
            return None;
        }
        let n = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
        if n == 0 || n + 4 > raw.len() {
            // zero-filled / truncated bin — record the hash so the SAME
            // static content registers as stale next poll; without this
            // a never-writing helper's zeros would never trip the
            // watchdog (h != last_hash forever → ensure() unreachable)
            self.last_hash = h;
            return None;
        }
        let parsed: BinFile = match serde_json::from_slice(&raw[4..4 + n]) {
            Ok(p) => p,
            Err(e) => {
                // changing-but-unparseable bytes = writer mid-update —
                // proven alive, so refresh the staleness clock instead of
                // letting a transient torn read look like a dead feed
                self.last_hash = h;
                self.last_change = Instant::now();
                self.seeded = true; // content demonstrably changed
                self.alive = true;
                self.note_live();
                // never spam: first failure only per feed
                if self.last_sample.cpu_tctl == 0.0 {
                    slog(&format!("bin parse failed: {e}"));
                }
                return None;
            }
        };
        self.last_hash = h;
        self.last_change = Instant::now();
        if !self.seeded {
            // first valid content we've ever seen — it could be a
            // leftover bin from a dead session (parses identically
            // forever). Don't publish until the bin CHANGES once —
            // a live writer always produces a second distinct parse
            // within ~2s, a stale file never does. (mtime can't be
            // used: memory-mapped writes never touch it.)
            self.seeded = true;
            return None;
        }
        self.alive = true;
        self.spawn_produced_write = true;
        self.note_live();
        self.last_sample = extract(&parsed);
        Some(self.last_sample.clone())
    }
}

/// Shared state published by the background sensor thread.
#[derive(Clone)]
pub struct SensorHandle {
    inner: Arc<Mutex<SysSample>>,
    /// bumped whenever a new sample lands — cheap "changed" signal.
    generation: Arc<AtomicU64>,
}

impl SensorHandle {
    pub fn latest(&self) -> SysSample {
        self.inner.lock().unwrap().clone()
    }
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
}

/// Spawn the background sensor thread (owns SensorFeed; blocking spawn /
/// staleness checks never stall the caller). The thread exits when `stop`
/// is set — dropping SensorFeed then reaps the helper child it spawned.
pub fn start_feed(stop: Arc<AtomicBool>) -> SensorHandle {
    let handle = SensorHandle {
        inner: Arc::new(Mutex::new(SysSample::default())),
        generation: Arc::new(AtomicU64::new(0)),
    };
    let h = handle.clone();
    std::thread::spawn(move || {
        let mut feed = SensorFeed::new();
        feed.ensure();
        // DXGI+PDH VRAM tracker — independent of the HWiNFO feed entirely
        // (no driver, no admin, no single-client contention), so both the
        // headless service and the editor resolve it for themselves
        let mut vram = crate::vram::VramTracker::new();
        let mut was_alive = false;
        while !stop.load(Ordering::Relaxed) {
            match feed.poll() {
                Some(mut s) => {
                    if !was_alive {
                        slog("feed live");
                    }
                    was_alive = true;
                    // overwrite only on a valid sample — a transient PDH
                    // gap (driver reload) keeps the last reading instead
                    // of flashing 0.0 GB
                    if let Some(tr) = vram.as_mut() {
                        if let Some(v) = tr.sample() {
                            s.vram_used = v.used_gb;
                            s.vram_total = v.total_gb;
                            s.vram_load = if v.total_gb > 0.0 {
                                v.used_gb / v.total_gb * 100.0
                            } else {
                                0.0
                            };
                        }
                    }
                    *h.inner.lock().unwrap() = s;
                    h.generation.fetch_add(1, Ordering::Relaxed);
                }
                None => {
                    // alive→dead transition: publish a dead marker once so
                    // the UI drops to "---" instead of freezing on the
                    // last values forever
                    if !feed.alive() && was_alive {
                        slog("feed dead — UI shows ---");
                        was_alive = false;
                        *h.inner.lock().unwrap() = SysSample::default();
                        h.generation.fetch_add(1, Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
        }
        // feed drops here → its `impl Drop` kills the SystemInfos child
    });
    handle
}

fn hash(b: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    b.hash(&mut h);
    h.finish()
}

// ---- single sensor-writer across OcyDash processes --------------------
// Headless AND the editor each run a feed — but only ONE may own the
// SystemInfos helper (it writes a single shared bin every process reads).
// The owner holds Local\OcyDashSensorWriter for its lifetime; readers
// retry the claim each dead-feed cycle and get promoted when the owner
// exits (the wait returns WAIT_ABANDONED).

static WRITER_MUTEX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();

fn writer_mutex() -> usize {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    *WRITER_MUTEX.get_or_init(|| unsafe {
        // Global\ — creating objects there requires SeCreateGlobalPrivilege
        // (admins/services only), so a NON-admin same-session process can
        // never squat this name to DoS the writer role. Local\ names are
        // open to every process in the session.
        let name: Vec<u16> = "Global\\OcyDashSensorWriter\0".encode_utf16().collect();
        // bInitialOwner=1 — an atomically-owned create closes the race
        // between CreateMutex and the first WaitForSingleObject(0),
        // during which another same-user process could acquire first
        // and squat the writer role forever
        let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if h.is_null() { 0 } else { h as usize }
    })
}

/// Try to claim the writer role. Returns true immediately for the owner
/// (recursive re-acquire is fine), false for readers while a live owner
/// holds it, true again after the owner dies (abandoned mutex).
fn claim_writer() -> bool {
    use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    let h = writer_mutex();
    if h == 0 {
        // fail CLOSED: acting as writer with no arbitration could put
        // two clients on the single-client HWiNFO driver — that's the
        // exact contention wedge this mutex exists to prevent
        return false;
    }
    unsafe {
        matches!(
            WaitForSingleObject(h as _, 0),
            WAIT_OBJECT_0 | WAIT_ABANDONED
        )
    }
}

/// A writer is alive if the embedded `systemTime` field advances within a
/// short window (memory-mapped writes don't touch mtime). Missing/corrupt
/// files bail instantly — no 2.3s sleep on dead candidates.
fn bin_alive(path: &PathBuf) -> bool {
    let t1 = match read_system_time(path) {
        Some(t) => t,
        None => return false,
    };
    std::thread::sleep(Duration::from_millis(2300));
    match read_system_time(path) {
        Some(t2) => t2 != t1,
        None => false,
    }
}

fn read_system_time(path: &PathBuf) -> Option<String> {
    // size-gate before reading — a planted giant bin must not be
    // slurped once per liveness probe per candidate
    if fs::metadata(path)
        .map(|m| m.len() > 128 * 1024)
        .unwrap_or(true)
    {
        return None;
    }
    let raw = fs::read(path).ok()?;
    if raw.len() < 4 {
        return None;
    }
    let n = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    if n == 0 || n + 4 > raw.len() {
        return None;
    }
    let v: BinFile = serde_json::from_slice(&raw[4..4 + n]).ok()?;
    if v.system_time.is_empty() {
        None
    } else {
        Some(v.system_time)
    }
}

fn pick(list: &[SensorEntry], needle: &str) -> f64 {
    preferred(list, needle)
        .or_else(|| list.first())
        .map_or(0., |e| num(&e.value))
}

fn preferred<'a>(list: &'a [SensorEntry], needle: &str) -> Option<&'a SensorEntry> {
    list.iter()
        .find(|e| e.checked)
        .or_else(|| list.iter().find(|e| e.sensorname.contains(needle)))
}

fn load_value(list: &[SensorEntry], needle: &str) -> (f64, bool) {
    // Preserve the original widget fallback but never trigger a page
    // from an unrelated first entry (e.g. one thread instead of Total).
    let selected = preferred(list, needle);
    let value = selected
        .or_else(|| list.first())
        .and_then(|e| numeric(&e.value));
    (
        value.unwrap_or_default(),
        selected.is_some() && value.is_some_and(|v| (0.0..=100.0).contains(&v)),
    )
}

/// Needle-scoped pick: consider only entries containing `needle`,
/// preferring a `checked` one among them. Needed for multi-reading
/// lists where the writer marks EVERY discrete-GPU entry checked — a
/// bare checked-first pick would grab whatever sorts first regardless
/// of the needle ("GPU Memory Clock" for a "Core Clock" query).
fn pick_prefer(list: &[SensorEntry], needle: &str) -> f64 {
    if let Some(e) = list
        .iter()
        .find(|e| e.checked && e.sensorname.contains(needle))
    {
        return num(&e.value);
    }
    if let Some(e) = list.iter().find(|e| e.sensorname.contains(needle)) {
        return num(&e.value);
    }
    pick(list, needle)
}

/// The GPU core clock specifically: NVIDIA/AMD name the reading exactly
/// 'GPU Clock' (long-form entries end with ': GPU Clock'), Intel says
/// 'GPU Core Clock'. Suffix-match the exact reading so 'GPU Memory
/// Clock', 'GPU Video Clock', 'GPU Effective Clock' and 'GPU Crossbar
/// Clock' can't collide — discrete (checked) entries first.
fn pick_gpu_core(list: &[SensorEntry]) -> f64 {
    if let Some(e) = list
        .iter()
        .find(|e| e.checked && e.sensorname.ends_with(": GPU Clock"))
    {
        return num(&e.value);
    }
    if let Some(e) = list.iter().find(|e| e.sensorname.ends_with(": GPU Clock")) {
        return num(&e.value);
    }
    0.0
}

/// Motherboard fan header matching an exact suffix (e.g. ": CPU").
fn pick_fan(list: &[SensorEntry], suffix: &str) -> f64 {
    list.iter()
        .find(|e| e.sensorname.ends_with(suffix))
        .map(|e| num(&e.value))
        .unwrap_or(0.0)
}

/// Best-effort pump detection: name containing "pump", then "system",
/// else the fastest mb header that isn't the CPU fan (pumps spin ~3-8k).
fn pick_pump(list: &[SensorEntry]) -> f64 {
    if let Some(e) = list
        .iter()
        .find(|e| e.sensorname.to_lowercase().contains("pump"))
    {
        return num(&e.value);
    }
    if let Some(e) = list
        .iter()
        .find(|e| e.sensorname.to_lowercase().contains("system"))
    {
        return num(&e.value);
    }
    list.iter()
        .filter(|e| !e.sensorname.ends_with(": CPU") && !e.sensorname.ends_with("CPU_OPT"))
        .map(|e| num(&e.value))
        .fold(0.0, f64::max)
}

fn to_pairs(list: &[SensorEntry]) -> Vec<(String, f64)> {
    list.iter()
        .map(|e| (e.sensorname.clone(), num(&e.value)))
        .collect()
}

fn extract(b: &BinFile) -> SysSample {
    let cpu = &b.cpu;
    let gpu = &b.gpu;
    let (cpu_load, cpu_valid) = load_value(&cpu.utilization_list, "Total CPU Usage");
    let (gpu_load, gpu_valid) = load_value(&gpu.utilization_list, "GPU");
    let mut s = SysSample {
        alive: true, // a fresh parse is the ONLY proof of a live feed
        cpu_tctl: pick(&cpu.temperature_list, "Tctl/Tdie"),
        cpu_load,
        load_valid: [cpu_valid, gpu_valid],
        cpu_power: pick(&cpu.power_draw_list, "Package"),
        gpu_temp: pick(&gpu.temperature_list, "GPU"),
        gpu_load,
        gpu_power: pick(&gpu.power_draw_list, "GPU"),
        cpu_fan: pick_fan(&cpu.fan_speed_list, ": CPU"),
        pump_fan: pick_pump(&cpu.fan_speed_list),
        gpu_fan: gpu
            .fan_speed_list
            .first()
            .map(|e| num(&e.value))
            .unwrap_or(0.0),
        cpu_name: cpu.name_list.first().map(text_of).unwrap_or_default(),
        gpu_name: gpu.name_list.first().map(text_of).unwrap_or_default(),
        ram_total: b.mem.total,
        ram_used: b.mem.used,
        ram_free: b.mem.free,
        ram_load: {
            let v = pick(&b.mem.utilization_list, "Memory");
            if v > 0.0 {
                v
            } else if b.mem.total > 0.0 {
                b.mem.used / b.mem.total * 100.0
            } else {
                0.0
            }
        },
        // clock auto-picks (verified live on 9800X3D + RTX 5070 Ti):
        // CPU — the per-core entries are 'Core N Clock (perf #X)' beside
        // per-thread 'Core N T0/T1 Effective Clock' values that idle in
        // the double digits; a single one of those on the panel reads as
        // nonsense, so the auto value is the MAX instantaneous core
        // clock (what CPU-Z users expect). 'Average Effective Clock'
        // stays in the override list for anyone preferring the honest
        // mean. Intel names differ slightly but match the same pattern.
        cpu_clock: {
            let per_core_max = cpu
                .clock_list
                .iter()
                .filter(|e| {
                    e.sensorname.starts_with("Core ")
                        && e.sensorname.contains(" Clock")
                        && !e.sensorname.contains("Effective")
                })
                .map(|e| num(&e.value))
                .fold(0.0f64, f64::max);
            if per_core_max > 0.0 {
                per_core_max
            } else {
                pick_prefer(&cpu.clock_list, "Effective")
            }
        },
        // GPU — NVIDIA/AMD call the core clock exactly 'GPU Clock';
        // 'GPU Core Clock' is an Intel-ism. Entries are long-form
        // 'SENSOR : READING', so a suffix test pins the reading exactly
        // ('GPU Memory Clock' et al. can't collide). pick_prefer scopes
        // needles to checked entries first because EVERY discrete-GPU
        // entry carries `checked` — a bare checked-first pick would mix
        // up core/memory clocks.
        gpu_core_clock: {
            let v = pick_gpu_core(&gpu.clock_list);
            if v > 0.0 {
                v
            } else {
                pick_prefer(&gpu.clock_list, "Core Clock")
            }
        },
        gpu_mem_clock: pick_prefer(&gpu.clock_list, "Memory Clock"),
        cpu_temps: Arc::new(to_pairs(&cpu.temperature_list)),
        cpu_loads: Arc::new(to_pairs(&cpu.utilization_list)),
        cpu_powers: Arc::new(to_pairs(&cpu.power_draw_list)),
        cpu_fans: Arc::new(to_pairs(&cpu.fan_speed_list)),
        gpu_temps: Arc::new(to_pairs(&gpu.temperature_list)),
        gpu_loads: Arc::new(to_pairs(&gpu.utilization_list)),
        gpu_powers: Arc::new(to_pairs(&gpu.power_draw_list)),
        gpu_fans: Arc::new(to_pairs(&gpu.fan_speed_list)),
        ram_loads: Arc::new(to_pairs(&b.mem.utilization_list)),
        cpu_clocks: Arc::new(to_pairs(&cpu.clock_list)),
        gpu_clocks: Arc::new(to_pairs(&gpu.clock_list)),
        ..Default::default()
    };
    for e in &cpu.temperature_list {
        if e.sensorname.contains("Die (average)") {
            s.cpu_die = num(&e.value);
        } else if e.sensorname.contains("CCD1") {
            s.cpu_ccd1 = num(&e.value);
        }
    }
    s
}

/// Serialize native readings into the EXACT JSON schema the vendor
/// helper wrote, then emit `OcypusRust.bin` = [u32 LE len][utf8 json].
/// Every OcyDash process (headless + editor) keeps parsing the same
/// contract — only the producer changed.
/// Emit the helper-schema bin AND return the parsed sample so the native
/// owner can publish without re-reading the file — %TEMP% is writable by
/// any same-user (non-admin) process, so trusting the file we just wrote
/// leaves a tamper/replace window on every poll. The file still lands on
/// disk for external readers (the editor process adopts it).
fn write_native_bin(rs: &[crate::hwinfo::Reading], path: &PathBuf) -> Option<SysSample> {
    use crate::hwinfo as hw;
    use serde_json::json;

    let mut cpu_t = Vec::new();
    let mut cpu_l = Vec::new();
    let mut cpu_p = Vec::new();
    let mut cpu_f = Vec::new();
    let mut cpu_ck = Vec::new();
    let mut gpu_t = Vec::new();
    let mut gpu_l = Vec::new();
    let mut gpu_p = Vec::new();
    let mut gpu_f = Vec::new();
    let mut gpu_ck = Vec::new();
    let mut cpu_name = String::new();
    let mut gpu_names: Vec<(bool, String)> = Vec::new(); // (discrete, name)
    let mut mem_used = 0.0f64;
    let mut mem_avail = 0.0f64;
    let mut mem_load = 0.0f64;

    // discrete GPU = name carrying a real board identity; the iGPU shows
    // up as bare "AMD Radeon". Marks its entries `checked` so pick()
    // prefers it — exactly what the helper's checked flags did.
    let discrete = |n: &str| {
        let l = n.to_lowercase();
        l.contains("geforce") || l.contains("rtx") || l.contains("arc") || l.contains("radeon rx")
    };

    for r in rs {
        let long = format!("{} : {}", r.sensor_name, r.name);
        match (r.loc, r.ty) {
            (hw::LOC_CPU, hw::TY_TEMP) => {
                cpu_t.push(json!({"sensorname": r.name, "value": r.value, "checked": r.name.contains("Tctl/Tdie")}));
            }
            (hw::LOC_CPU, hw::TY_USAGE) => {
                cpu_l.push(json!({"sensorname": r.name, "value": r.value, "checked": r.name.contains("Total CPU Usage")}));
            }
            (hw::LOC_CPU, hw::TY_POWER) => {
                cpu_p.push(json!({"sensorname": r.name, "value": r.value, "checked": r.name.contains("Package")}));
            }
            (hw::LOC_CPU, hw::TY_FAN) => {
                cpu_f.push(json!({"sensorname": long, "value": r.value, "checked": false}));
            }
            (hw::LOC_CPU, hw::TY_CLOCK) => {
                cpu_ck.push(json!({"sensorname": r.name, "value": r.value, "checked": r.name.contains("Effective")}));
            }
            (hw::LOC_MOBO, hw::TY_FAN) | (hw::LOC_COOLER, hw::TY_FAN) => {
                // "{mobo} : CPU" ends with ": CPU" → pick_fan's suffix match
                cpu_f.push(json!({"sensorname": long, "value": r.value, "checked": false}));
            }
            (hw::LOC_MOBO, hw::TY_TEMP) => {
                cpu_t.push(json!({"sensorname": long, "value": r.value, "checked": false}));
            }
            (hw::LOC_GPU, hw::TY_TEMP) => {
                gpu_t.push(json!({"sensorname": long, "value": r.value, "checked": discrete(&r.sensor_name)}));
            }
            (hw::LOC_GPU, hw::TY_USAGE) => {
                gpu_l.push(json!({"sensorname": long, "value": r.value, "checked": discrete(&r.sensor_name)}));
            }
            (hw::LOC_GPU, hw::TY_POWER) => {
                gpu_p.push(json!({"sensorname": long, "value": r.value, "checked": discrete(&r.sensor_name)}));
            }
            (hw::LOC_GPU, hw::TY_FAN) => {
                gpu_f.push(json!({"sensorname": long, "value": r.value, "checked": discrete(&r.sensor_name)}));
            }
            (hw::LOC_GPU, hw::TY_CLOCK) => {
                gpu_ck.push(json!({"sensorname": long, "value": r.value, "checked": discrete(&r.sensor_name)}));
            }
            (hw::LOC_SYSTEM, hw::TY_OTHER) => match r.name.as_str() {
                "Physical Memory Used" => mem_used = r.value / 1024.0,
                "Physical Memory Available" => mem_avail = r.value / 1024.0,
                "Physical Memory Load" => mem_load = r.value,
                _ => {}
            },
            _ => {}
        }
        if r.loc == hw::LOC_CPU && cpu_name.is_empty() && !r.sensor_name.is_empty() {
            cpu_name = r.sensor_name.clone();
        }
        if r.loc == hw::LOC_GPU && !gpu_names.iter().any(|(_, n)| n == &r.sensor_name) {
            gpu_names.push((discrete(&r.sensor_name), r.sensor_name.clone()));
        }
    }
    gpu_names.sort_by_key(|(d, _)| !*d); // discrete first → name_list.first()

    let entry = |n: &str, v: f64| json!({"sensorname": n, "value": v, "checked": false});
    let names = |v: Vec<String>| -> serde_json::Value {
        json!(
            v.iter()
                .map(|n| json!({"sensorname": n, "value": n, "checked": false}))
                .collect::<Vec<_>>()
        )
    };
    let body = json!({
        "cpuLayout": {
            "temperature_list": cpu_t,
            "utilization_list": cpu_l,
            "powerDraw_list": cpu_p,
            "fanSpeed_list": cpu_f,
            "clock_list": cpu_ck,
            "name_list": names(vec![cpu_name]),
        },
        "graphics": {
            "temperature_list": gpu_t,
            "utilization_list": gpu_l,
            "powerDraw_list": gpu_p,
            "fanSpeed_list": gpu_f,
            "clock_list": gpu_ck,
            "name_list": names(gpu_names.into_iter().map(|(_, n)| n).collect()),
        },
        "memLayout": {
            "used": mem_used,
            "total": mem_used + mem_avail,
            "free": mem_avail,
            "utilization_list": [entry("Physical Memory Load", mem_load)],
        },
        // advancing timestamp — the aliveness heartbeat every reader keys on
        "systemTime": chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
    });
    let bytes = serde_json::to_vec(&body).unwrap_or_default();
    let mut out = Vec::with_capacity(bytes.len() + 4);
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&bytes);
    let _ = fs::write(path, out);
    // re-parse the same Value through the identical schema → zero drift
    // between what readers see on disk and what we publish directly
    serde_json::from_value::<BinFile>(body)
        .ok()
        .map(|b| extract(&b))
}

/// The interactive user's temp dir — forced onto spawned helpers via
/// TEMP/TMP env, so their bin lands exactly where we read it.
fn user_temp() -> PathBuf {
    temp_roots()
        .into_iter()
        .next()
        .unwrap_or_else(std::env::temp_dir)
}

fn bin_path(name: &str) -> PathBuf {
    user_temp().join(format!("{name}.bin"))
}

/// Append a line to %APPDATA%\ocydash\sensors.log — the release build is
/// windowless, so this file is the only way to see what the feed did in
/// production (spawns, adoptions, recoveries, transitions).
pub(crate) fn slog(msg: &str) {
    eprintln!("[sensors] {msg}");
    let Ok(ap) = std::env::var("APPDATA") else {
        return;
    };
    let dir = PathBuf::from(ap).join("ocydash");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("sensors.log");
    // The service runs for weeks — rotate at 1 MiB, keeping one old file.
    const MAX_LOG_BYTES: u64 = 1024 * 1024;
    if fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let old = dir.join("sensors.log.1");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&path, &old);
    }
    let line = format!("{} {msg}\n", chrono::Local::now().format("%H:%M:%S"));
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

/// First existing SystemInfos.exe across all layouts: `<exe>\SystemInfos\`
/// (installed) → `vendor\SystemInfos\` or a workspace `resources\` SDK
/// tree relative to any ancestor (dev) → the vendor's own install dir.
fn helper_path() -> Option<PathBuf> {
    crate::deps::resolve(&[
        r"SystemInfos\SystemInfos.exe",
        r"vendor\SystemInfos\SystemInfos.exe",
        r"resources\main\SDK\VC#\SystemInfos\vs2008\bin\x64\Release\SystemInfos.exe",
    ])
    .or_else(|| {
        let p = PathBuf::from(HELPER_DIR).join(HELPER_EXE);
        p.exists().then_some(p)
    })
}

/// Helper-class image names — anything that loads HWiNFO64.dll and
/// parks on the single-client HWiNFO_214 driver slot. SensorProbe is
/// our own debug binary; it still counts as a contender.
const HELPER_IMAGES: [&str; 2] = ["SystemInfos.exe", "SensorProbe.exe"];

/// Kill every helper-class process — any survivor is a stale writer or
/// a zombie holding a bin file / the driver slot. `/T` reaps children.
/// Silent now that we run elevated (a non-admin taskkill can't touch
/// the driver-protected process).
fn kill_helpers() {
    for image in HELPER_IMAGES {
        let _ = Command::new(crate::deps::system32("taskkill.exe"))
            .args(["/F", "/T", "/IM", image])
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// First-claim field wipe — runs ONCE when this process becomes the
/// sensor writer. Kills every helper-class process (incl. leftovers a
/// user shell couldn't touch) and deletes every stale `Ocypus*.bin` in
/// all temp roots, so no dead file can ever be adopted or flash old
/// numbers on the panel. The HWiNFO driver is single-client: an
/// orphaned writer would park our fresh spawn in GPU enumeration
/// writing a 64KB zero bin forever — clean field first.
fn purge_field() {
    slog("writer purge: killing helper-class processes, wiping stale bins");
    kill_helpers();
    // give killed helpers a beat to release the driver slot
    std::thread::sleep(Duration::from_millis(1500));
    for dir in temp_roots() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let stale = p
                .file_name()
                .map(|n| n.to_string_lossy() == OUR_BIN)
                .unwrap_or(false);
            if stale {
                let _ = fs::remove_file(&p);
            }
        }
    }
}

/// Two consecutive spawned helpers wrote nothing — the stall is below
/// our process level (verified empirically: after an S3 resume the
/// helper's GPU/monitor enumeration can deadlock in the kernel — the
/// official binary hangs identically; `amduw23g` was seen failing to
/// unload, the iGPU stuck Off Line, DISPLAY devices surprise-removed).
/// Recovery attempt: restart every display-adapter device stack and the
/// HWiNFO kernel driver, then let the normal respawn try once more on
/// a reset field. Runs at most once per dead period. A deeper wedge
/// (hung EC/kernel driver that ignores restarts) still ends at "---"
/// until reboot — logged loudly so it's diagnosable.
fn escalate_recovery() {
    slog("STALL ESCALATION: restarting display adapters + HWiNFO driver");
    // restart display adapters — wakes D3-stuck iGPUs and re-runs a
    // wedged vendor driver stack (screen may flicker once)
    // tools resolved via GetSystemDirectoryW — $env:SystemRoot can be
    // shadowed by a user-level HKCU\Environment value, which would let a
    // planted pnputil.exe/sc.exe run ELEVATED inside this PS context
    let pnputil = crate::deps::ps_quote(&crate::deps::system32("pnputil.exe").to_string_lossy());
    let ps = format!(
        "Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | \
         ForEach-Object {{ & '{pnputil}' /restart-device $_.InstanceId }}"
    );
    let _ = Command::new(crate::deps::system32(
        r"WindowsPowerShell\v1.0\powershell.exe",
    ))
    .args(["-NoProfile", "-Command", &ps])
    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status();
    // restart the HWiNFO kernel driver (service name is versioned —
    // HWiNFO_214 etc. — so resolve it dynamically); a live client must
    // be dead first or the service pins in STOP_PENDING
    let sc = crate::deps::ps_quote(&crate::deps::system32("sc.exe").to_string_lossy());
    let ps = format!(
        "$sc = '{sc}'; \
         Get-CimInstance Win32_SystemDriver -Filter \"Name like 'HWiNFO%'\" \
         | Where-Object {{$_.State -eq 'Running'}} | ForEach-Object {{ \
         & $sc stop $_.Name | Out-Null; Start-Sleep 3; \
         & $sc start $_.Name | Out-Null }}"
    );
    let _ = Command::new(crate::deps::system32(
        r"WindowsPowerShell\v1.0\powershell.exe",
    ))
    .args(["-NoProfile", "-Command", &ps])
    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status();
    slog("escalation done — respawning on reset field");
}

/// Elevated self-clean at headless startup — the app's own admin token
/// can kill what the user's shell cannot: previous ocydash.exe
/// instances (they hold the single-instance mutex AND their helper)
/// plus orphaned helper-class processes parked on the single-client
/// HWiNFO driver. Called from main() BEFORE run_headless so the fresh
/// instance inherits a clean field without any user intervention.
///
/// Only OLDER ocydash instances are killed (StartTime strictly before
/// ours) — a launch race can't make two fresh instances murder each
/// other; equal timestamps fall through to the mutex.
pub fn startup_cleanup() {
    slog("startup cleanup: killing older ocydash + helper processes");
    // older ocydash.exe instances — powershell for StartTime ordering
    let me = std::process::id();
    let ps = format!(
        "$s=Get-Process -Id {me} -ErrorAction SilentlyContinue; \
         Get-Process ocydash -ErrorAction SilentlyContinue | \
         Where-Object {{ $_.Id -ne {me} -and $s -ne $null -and \
         $_.StartTime -lt $s.StartTime }} | Stop-Process -Force"
    );
    let _ = Command::new(crate::deps::system32(
        r"WindowsPowerShell\v1.0\powershell.exe",
    ))
    .args(["-NoProfile", "-Command", &ps])
    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .status();
    kill_helpers();
}

/// Temp roots to scan — explicit user-profile paths come first because
/// elevation / Task Scheduler can make `temp_dir()` resolve to a system
/// dir while SystemInfos.exe (and every other writer) still lands in the
/// INTERACTIVE user's `C:\Users\<user>\AppData\Local\Temp`.
fn temp_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(up) = std::env::var("USERPROFILE") {
        roots.push(PathBuf::from(up).join(r"AppData\Local\Temp"));
    }
    if let (Ok(drive), Ok(user)) = (std::env::var("SystemDrive"), std::env::var("USERNAME")) {
        roots.push(
            PathBuf::from(drive)
                .join("Users")
                .join(user)
                .join(r"AppData\Local\Temp"),
        );
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(la).join("Temp"));
    }
    // our own env-derived temp (where OUR spawned helper writes — it
    // inherits our env) plus the system temp for SYSTEM-context writers
    roots.push(std::env::temp_dir());
    roots.push(PathBuf::from(r"C:\Windows\Temp"));
    roots
}

/// All plausible live feed files: our own bin first, then any other
/// `Ocypus*.bin` writer (official app, probe helpers) in every temp root
/// the helper can land in. Roots are deduped case-insensitively.
fn bin_candidates() -> Vec<PathBuf> {
    let mut out = vec![bin_path(OUR_NAME)];
    let mut seen = std::collections::HashSet::new();
    for dir in temp_roots() {
        if !seen.insert(dir.to_string_lossy().to_lowercase()) {
            continue;
        }
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                // adopt ONLY our exact bin name — a `Ocypus*` glob lets a
                // same-user process plant `OcypusFake.bin` (ticking
                // systemTime is easy to fake) and feed forged sensor
                // values to the LCD. Our writer always emits OUR_BIN.
                let is_bin = p
                    .file_name()
                    .map(|n| n.to_string_lossy() == OUR_BIN)
                    .unwrap_or(false);
                if is_bin && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

impl Drop for SensorFeed {
    fn drop(&mut self) {
        if let Some(c) = &mut self.child {
            // SystemInfos.exe may be driver-protected; best-effort kill
            // (mirrors official app behaviour).
            let _ = c.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn smart_inputs_distinguish_real_zero_from_missing_or_malformed_loads() {
        let b:super::BinFile=serde_json::from_str(r#"{"cpuLayout":{"utilization_list":[{"sensorname":"Core 2","value":99}]},"graphics":{"utilization_list":[{"sensorname":"GPU Load","checked":true,"value":"0"}]}}"#).unwrap();
        let sample = super::extract(&b);
        assert_eq!(sample.cpu_load, 99.0);
        assert_eq!(sample.smart_loads(), [None, Some(0.0)]);
        let b:super::BinFile=serde_json::from_str(r#"{"cpuLayout":{"utilization_list":[{"sensorname":"Total CPU Usage","value":"n/a"}]}}"#).unwrap();
        assert_eq!(super::extract(&b).smart_loads(), [None, None]);
    }
    use crate::hwinfo::{LOC_CPU, LOC_GPU, Reading, TY_CLOCK, TY_USAGE};

    fn clock(loc: u32, sensor: &str, name: &str, value: f64) -> Reading {
        Reading {
            loc,
            ty: if loc == LOC_CPU || loc == LOC_GPU {
                TY_CLOCK
            } else {
                TY_USAGE
            },
            subtype: 0,
            sensor_name: sensor.into(),
            name: name.into(),
            value,
            units: "MHz".into(),
        }
    }

    /// The bin schema must round-trip clock lists end-to-end, and the
    /// auto-picks must land on the right entries — verified live on the
    /// 9800X3D + RTX 5070 Ti naming ("GPU Clock", "Core N Clock (perf..)").
    #[test]
    fn clock_schema_roundtrip() {
        let rs = vec![
            clock(
                LOC_CPU,
                "AMD Ryzen 7 9800X3D",
                "Core 0 Clock (perf #4)",
                4700.0,
            ),
            clock(
                LOC_CPU,
                "AMD Ryzen 7 9800X3D",
                "Core 1 Clock (perf #3)",
                5215.0,
            ),
            clock(
                LOC_CPU,
                "AMD Ryzen 7 9800X3D",
                "Core 0 T0 Effective Clock",
                750.0,
            ),
            clock(LOC_GPU, "AMD Radeon", "GPU Clock", 600.0),
            clock(LOC_GPU, "NVIDIA GeForce RTX 5070 Ti", "GPU Clock", 2625.0),
            clock(
                LOC_GPU,
                "NVIDIA GeForce RTX 5070 Ti",
                "GPU Memory Clock",
                1750.0,
            ),
            clock(
                LOC_GPU,
                "NVIDIA GeForce RTX 5070 Ti",
                "GPU Effective Clock",
                2600.0,
            ),
        ];
        let path = std::env::temp_dir().join("ocydash_schema_test.bin");
        let s = super::write_native_bin(&rs, &path).expect("bin write+parse");
        let _ = std::fs::remove_file(&path);
        assert_eq!(s.gpu_core_clock, 2625.0, "discrete 'GPU Clock' wins");
        assert_eq!(s.gpu_mem_clock, 1750.0, "discrete memory clock wins");
        assert_eq!(
            s.cpu_clock, 5215.0,
            "max per-core clock, not idle thread-effective"
        );
        assert_eq!(s.gpu_clocks.len(), 4, "all gpu clock entries kept");
        assert_eq!(s.cpu_clocks.len(), 3, "all cpu clock entries kept");
    }
}
