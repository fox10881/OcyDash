//! Display engine — owns the serial port on a dedicated writer thread.
//! Producer hands over pre-encoded JPEG frames via a latest-wins slot;
//! the thread also injects the 1.5s `0x11` keepalive, drains device
//! responses, and auto-reconnects on write failure.

use crate::protocol::{
    FrameParser, KEY_GET_INFO, KEY_LIVE, Response, cmd_frame, jpeg_frame,
};
use serialport::{SerialPort, SerialPortType};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const VID: u16 = 0x33C3;
pub const PID: u16 = 0x7789;
pub const BAUD: u32 = 2_000_000;
const KEEPALIVE: Duration = Duration::from_millis(1500);
const RECONNECT: Duration = Duration::from_millis(1500);

struct Shared {
    frame: Mutex<Option<(Instant, Vec<u8>)>>,
    cv: Condvar,
    /// Pre-built command frames queued by the editor IPC channel.
    cmds: Mutex<VecDeque<Vec<u8>>>,
}
type FrameSlot = Arc<Shared>;
type PendingLive = Arc<Mutex<Option<Instant>>>;

#[derive(Default, Clone)]
pub struct EngineStats {
    pub connected: bool,
    pub port: String,
    pub frames_sent: u64,
    pub last_jpeg_bytes: usize,
    pub last_err: String,
}

#[derive(Clone)]
pub struct EngineHandle {
    slot: FrameSlot,
    pub stats: Arc<Mutex<EngineStats>>,
    stop: Arc<AtomicBool>,
}

impl EngineHandle {
    /// Queue a pre-encoded JPEG frame (latest wins; slow frames are dropped).
    pub fn push_frame(&self, jpeg: Vec<u8>) {
        *self.slot.frame.lock().unwrap() = Some((Instant::now(), jpeg));
        self.slot.cv.notify_one();
    }

    /// Queue a protocol command frame to be written on the serial writer.
    pub fn push_command(&self, key: u8, value: &[u8]) {
        self.slot
            .cmds
            .lock()
            .unwrap()
            .push_back(cmd_frame(key, value));
        self.slot.cv.notify_one();
    }

    pub fn stats(&self) -> EngineStats {
        self.stats.lock().unwrap().clone()
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.slot.cv.notify_one();
    }
}

pub fn find_port() -> Option<String> {
    let ports = serialport::available_ports().ok()?;
    for p in &ports {
        if let SerialPortType::UsbPort(u) = &p.port_type
            && u.vid == VID
            && u.pid == PID
        {
            return Some(p.port_name.clone());
        }
    }
    None
}

fn open_port(path: &str) -> std::io::Result<Box<dyn SerialPort>> {
    let mut port = serialport::new(path, BAUD)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(Duration::from_millis(50))
        .open()?;
    let _ = port.write_data_terminal_ready(true);
    Ok(port)
}

fn reader_thread(
    mut port: Box<dyn SerialPort>,
    stop: Arc<AtomicBool>,
    pending: PendingLive,
    metrics: Metrics,
) {
    std::thread::spawn(move || {
        let mut parser = FrameParser::new();
        let mut responses = Vec::new();
        let mut buf = [0u8; 8192];
        // consecutive non-timeout errors → the port is dead (device
        // unplugged / engine dropped the writer half). Exit instead of
        // spinning forever — a leaked reader keeps its cloned COM handle
        // open and blocks the engine's next reconnect attempt
        let mut dead = 0u32;
        let mut reported_live = false;
        while !stop.load(Ordering::Relaxed) {
            match port.read(&mut buf) {
                Ok(n) if n > 0 => {
                    dead = 0;
                    parser.push(&buf[..n], &mut responses);
                    for r in responses.drain(..) {
                        let Response::Frame { key, payload } = r;
                        if key == KEY_LIVE && payload.len() == 1 {
                            if let Some(start) = pending.lock().unwrap().take() {
                                let _ =
                                    metrics.try_send(Reading::Reply(start.elapsed(), payload[0]));
                            }
                        }
                        if key == KEY_LIVE && !reported_live && payload.len() == 1 {
                            log(&format!("live response status 0x{:02X}", payload[0]));
                            reported_live = true;
                        }
                        match std::str::from_utf8(&payload) {
                            Ok(t) if t.starts_with('{') => {
                                log(&format!("[dev <-] key=0x{key:02X} {t}"));
                            }
                            _ => {
                                if payload != [0u8] {
                                    log(&format!("[dev <-] key=0x{key:02X} {payload:02X?}"));
                                }
                            }
                        }
                    }
                }
                Ok(_) => {}
                Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => {
                    dead += 1;
                    if dead >= 25 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
    });
}

/// Start the engine on a background thread. Reconnects forever on errors.
pub fn start(port_name: Option<String>, stop: Arc<AtomicBool>) -> EngineHandle {
    let slot = Arc::new(Shared {
        frame: Mutex::new(None),
        cv: Condvar::new(),
        cmds: Mutex::new(VecDeque::new()),
    });
    let stats = Arc::new(Mutex::new(EngineStats::default()));
    let handle = EngineHandle {
        slot: slot.clone(),
        stats: stats.clone(),
        stop: stop.clone(),
    };
    std::thread::spawn(move || engine_loop(port_name, slot, stats, stop));
    handle
}

fn engine_loop(
    mut port_name: Option<String>,
    slot: FrameSlot,
    stats: Arc<Mutex<EngineStats>>,
    stop: Arc<AtomicBool>,
) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // The pseudo-handle refers only to this serial writer and needs no close.
    let writer = unsafe { GetCurrentThread() };
    if unsafe { SetThreadPriority(writer, THREAD_PRIORITY_ABOVE_NORMAL) } == 0 {
        log(&format!(
            "writer priority failed: {}",
            std::io::Error::last_os_error()
        ));
    } else {
        log(&format!("writer priority={} (Above Normal)", unsafe {
            GetThreadPriority(writer)
        }));
    }
    let metrics = start_metrics();
    let mut pending = PendingLive::default();
    let mut previous_frame: Option<Instant> = None;
    let mut port: Option<Box<dyn SerialPort>> = None;
    let mut last_keepalive = Instant::now() - KEEPALIVE;

    while !stop.load(Ordering::Relaxed) {
        // (re)connect phase
        if port.is_none() {
            let name = port_name.clone().or_else(find_port);
            match name.as_deref().map(open_port) {
                Some(Ok(p)) => {
                    let mut p = p;
                    pending = PendingLive::default();
                    previous_frame = None;
                    if let Ok(rx) = p.try_clone() {
                        reader_thread(rx, stop.clone(), pending.clone(), metrics.clone());
                    }
                    handshake(&mut *p);
                    port = Some(p);
                    port_name = name;
                    {
                        let mut st = stats.lock().unwrap();
                        st.connected = true;
                        st.port = port_name.clone().unwrap_or_default();
                        st.last_err.clear();
                        log(&format!("connected {}", st.port));
                    }
                    *pending.lock().unwrap() = Some(Instant::now());
                    let _ = port.as_mut().unwrap().write_all(&cmd_frame(KEY_LIVE, &[]));
                    last_keepalive = Instant::now();
                }
                _ => {
                    stats.lock().unwrap().connected = false;
                    stats.lock().unwrap().last_err = "device not found".into();
                    std::thread::sleep(RECONNECT);
                    continue;
                }
            }
        }

        // take newest frame or wait for keepalive deadline (or a command)
        let frame = {
            let mut g = slot.frame.lock().unwrap();
            let has_cmd = !slot.cmds.lock().unwrap().is_empty();
            if g.is_none() && !has_cmd {
                let remain = KEEPALIVE.saturating_sub(last_keepalive.elapsed());
                let (g2, _) = slot.cv.wait_timeout(g, remain).unwrap();
                g = g2;
            }
            g.take()
        };

        let p = port.as_mut().unwrap();
        let mut failed = false;
        // drain queued protocol commands first (device settings, restart...)
        let cmds: Vec<Vec<u8>> = {
            let mut q = slot.cmds.lock().unwrap();
            q.drain(..).collect()
        };
        for cmd in cmds {
            if p.write_all(&cmd).and_then(|_| p.flush()).is_err() {
                failed = true;
                break;
            }
            log(&format!("command sent ({} bytes)", cmd.len()));
        }
        if failed {
            // fall through to reconnect handling below
        } else if let Some((queued, jpeg)) = frame {
            let queue = queued.elapsed();
            let n = jpeg.len();
            let frame = jpeg_frame(&jpeg);
            let start = Instant::now();
            if p.write_all(&frame).and_then(|_| p.flush()).is_err() {
                failed = true;
            } else {
                let now = Instant::now();
                let gap = previous_frame
                    .replace(now)
                    .map(|t| now - t)
                    .unwrap_or_default();
                let _ = metrics.try_send(Reading::Frame(queue, now - start, gap));
                let mut st = stats.lock().unwrap();
                st.frames_sent += 1;
                st.last_jpeg_bytes = n;
            }
        } else if last_keepalive.elapsed() >= KEEPALIVE {
            let start = Instant::now();
            let unanswered = pending.lock().unwrap().replace(start).is_some();
            let _ = metrics.try_send(Reading::Live(start - last_keepalive, unanswered));
            if p.write_all(&cmd_frame(KEY_LIVE, &[]))
                .and_then(|_| p.flush())
                .is_err()
            {
                failed = true;
            } else {
                last_keepalive = Instant::now();
            }
        } else {
            std::thread::sleep(Duration::from_millis(5));
        }

        if failed {
            log("write failed — reconnecting");
            stats.lock().unwrap().connected = false;
            stats.lock().unwrap().last_err = "write failed".into();
            port = None;
            std::thread::sleep(RECONNECT);
        }
    }

    // graceful: clear screen
    if let Some(p) = port.as_mut() {
        let _ = p.write_all(&crate::protocol::CLEAR_SEQ);
        let _ = p.flush();
        std::thread::sleep(Duration::from_millis(120));
    }
}

fn handshake(port: &mut dyn SerialPort) {
    let _ = port.write_all(&cmd_frame(KEY_GET_INFO, &[]));
    let _ = port.flush();
    std::thread::sleep(Duration::from_millis(300));
    // Apply persisted device settings (brightness, motion timeout, ...).
    let settings = crate::device_cmd::load_settings();
    for cmd in settings.commands() {
        let _ = port.write_all(&cmd_frame(cmd.key, &cmd.value));
    }
    let _ = port.flush();
}

fn log(message: &str) {
    crate::sensors::slog(&format!(
        "display {} {message}",
        chrono::Local::now().date_naive()
    ));
}

type Metrics = std::sync::mpsc::SyncSender<Reading>;

enum Reading {
    Frame(Duration, Duration, Duration),
    Live(Duration, bool),
    Reply(Duration, u8),
}

// Keep disk I/O off the serial writer. Under overload drop telemetry, never block USB.
// A frame gap includes intentionally unchanged content, not just scheduling delay.
fn start_metrics() -> Metrics {
    let (tx, rx) = std::sync::mpsc::sync_channel(256);
    std::thread::spawn(move || {
        let mut since = Instant::now();
        let mut last_warning = since - Duration::from_secs(2);
        let mut peak = [0u128; 5];
        let (mut frames, mut replies, mut unanswered) = (0u64, 0u64, 0u64);
        for reading in rx {
            let mut warning = None;
            match reading {
                Reading::Frame(queue, write, gap) => {
                    frames += 1;
                    let (q, w, g) = (queue.as_millis(), write.as_millis(), gap.as_millis());
                    peak[0] = peak[0].max(q);
                    peak[1] = peak[1].max(w);
                    peak[2] = peak[2].max(g);
                    if q >= 100 || w >= 50 || g >= 2500 {
                        warning = Some(format!("frame queue={q}ms write={w}ms gap={g}ms"));
                    }
                }
                Reading::Live(interval, missing) => {
                    unanswered += u64::from(missing);
                    let late = interval.saturating_sub(KEEPALIVE).as_millis();
                    peak[3] = peak[3].max(late);
                    if late >= 100 || missing {
                        warning = Some(format!("live late={late}ms prior_reply_missing={missing}"));
                    }
                }
                Reading::Reply(elapsed, status) => {
                    replies += 1;
                    let ms = elapsed.as_millis();
                    peak[4] = peak[4].max(ms);
                    if ms >= 100 || status != 0 || replies == 1 && frames == 0 {
                        warning = Some(format!("live reply={ms}ms status=0x{status:02X}"));
                    }
                }
            }
            if let Some(message) = warning
                && last_warning.elapsed() >= Duration::from_secs(2)
            {
                log(&message);
                last_warning = Instant::now();
            }
            if since.elapsed() >= Duration::from_secs(30) {
                let [q, w, g, l, r] = peak;
                log(&format!(
                    "frames={frames} live_replies={replies} unanswered={unanswered} max_ms queue={q} write={w} frame_gap={g} live_late={l} reply={r}"
                ));
                since = Instant::now();
                peak = [0; 5];
                (frames, replies, unanswered) = (0, 0, 0);
            }
        }
    });
    tx
}
