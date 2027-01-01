//! Theme model — the full visual state of a display layout.
//! Serialized to JSON under `%APPDATA%\ocydash\themes\`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[path = "smart.rs"]
pub mod smart;

/// User-space canvas size (before rotation). Rotation 90/270 swaps these.
pub const CANVAS_W: usize = 640;
pub const CANVAS_H: usize = 480;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Theme {
    pub name: String,
    /// Physical mount rotation of the panel, degrees CW: 0/90/180/270.
    #[serde(default)]
    pub rotation: u16,
    #[serde(default)]
    pub jpeg_quality: u8,
    #[serde(default)]
    pub background: Background,
    #[serde(default)]
    pub widgets: Vec<Widget>,
    /// monotonically increasing id for new widgets
    #[serde(default)]
    pub next_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<Box<smart::Smart>>,
    /// Only honored in the editor's temporary preview channel.
    #[serde(default, skip_serializing)]
    pub preview_page: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum Background {
    #[serde(rename = "color")]
    Color { color: [u8; 3] },
    #[serde(rename = "image")]
    Image { path: String },
    #[serde(rename = "video")]
    Video { path: String, fps: u8 },
}

impl Default for Background {
    fn default() -> Self {
        Background::Color { color: [8, 10, 16] }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
pub enum WidgetKind {
    CpuTemp,
    GpuTemp,
    CpuDieTemp,
    CpuLoad,
    GpuLoad,
    CpuPower,
    GpuPower,
    CpuFan,
    PumpFan,
    GpuFan,
    CpuName,
    GpuName,
    RamTotal,
    RamUsed,
    RamFree,
    RamLoad,
    GpuVramUsed,
    GpuVramTotal,
    GpuVramLoad,
    CpuClock,
    GpuCoreClock,
    GpuMemClock,
    Clock,
    CustomText { text: String },
    HistorySparkline,
    HistoryMinMax,
}

impl WidgetKind {
    pub const ALL: &'static [(&'static str, WidgetKind)] = &[
        ("CPU Temp", WidgetKind::CpuTemp),
        ("GPU Temp", WidgetKind::GpuTemp),
        ("CPU Die", WidgetKind::CpuDieTemp),
        ("CPU Load", WidgetKind::CpuLoad),
        ("GPU Load", WidgetKind::GpuLoad),
        ("CPU Power", WidgetKind::CpuPower),
        ("GPU Power", WidgetKind::GpuPower),
        ("CPU Fan", WidgetKind::CpuFan),
        ("Pump Fan", WidgetKind::PumpFan),
        ("GPU Fan", WidgetKind::GpuFan),
        ("CPU Name", WidgetKind::CpuName),
        ("GPU Name", WidgetKind::GpuName),
        ("RAM Total", WidgetKind::RamTotal),
        ("RAM Used", WidgetKind::RamUsed),
        ("RAM Free", WidgetKind::RamFree),
        ("RAM Load", WidgetKind::RamLoad),
        ("VRAM Used", WidgetKind::GpuVramUsed),
        ("VRAM Total", WidgetKind::GpuVramTotal),
        ("VRAM Load", WidgetKind::GpuVramLoad),
        ("CPU Clock", WidgetKind::CpuClock),
        ("GPU Core Clock", WidgetKind::GpuCoreClock),
        ("GPU Memory Clock", WidgetKind::GpuMemClock),
        ("Clock", WidgetKind::Clock),
        (
            "Custom Text",
            WidgetKind::CustomText {
                text: String::new(),
            },
        ),
        ("History Sparkline", WidgetKind::HistorySparkline),
        ("Min/Max/Avg", WidgetKind::HistoryMinMax),
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::CpuTemp => "CPU Temp",
            Self::GpuTemp => "GPU Temp",
            Self::CpuDieTemp => "CPU Die",
            Self::CpuLoad => "CPU Load",
            Self::GpuLoad => "GPU Load",
            Self::CpuPower => "CPU Power",
            Self::GpuPower => "GPU Power",
            Self::CpuFan => "CPU Fan",
            Self::PumpFan => "Pump Fan",
            Self::GpuFan => "GPU Fan",
            Self::CpuName => "CPU Name",
            Self::GpuName => "GPU Name",
            Self::RamTotal => "RAM Total",
            Self::RamUsed => "RAM Used",
            Self::RamFree => "RAM Free",
            Self::RamLoad => "RAM Load",
            Self::GpuVramUsed => "VRAM Used",
            Self::GpuVramTotal => "VRAM Total",
            Self::GpuVramLoad => "VRAM Load",
            Self::CpuClock => "CPU Clock",
            Self::GpuCoreClock => "GPU Core Clock",
            Self::GpuMemClock => "GPU Memory Clock",
            Self::Clock => "Clock",
            Self::CustomText { .. } => "Custom Text",
            Self::HistorySparkline => "History Sparkline",
            Self::HistoryMinMax => "Min/Max/Avg",
        }
    }

    /// Sensor category this kind draws its value from (drives the
    /// Inspector's hardware-override dropdown). Name/RAM-GB/Clock/Text
    /// widgets have no selectable list.
    pub fn sensor_cat(&self) -> Option<crate::sensors::SensorCat> {
        use crate::sensors::SensorCat::*;
        Some(match self {
            Self::CpuTemp | Self::CpuDieTemp => CpuTemp,
            Self::CpuLoad => CpuLoad,
            Self::CpuPower => CpuPower,
            Self::CpuFan | Self::PumpFan => CpuFan,
            Self::GpuTemp => GpuTemp,
            Self::GpuLoad => GpuLoad,
            Self::GpuPower => GpuPower,
            Self::GpuFan => GpuFan,
            Self::RamLoad => RamLoad,
            Self::CpuClock => CpuClock,
            Self::GpuCoreClock | Self::GpuMemClock => GpuClock,
            _ => return None,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

/// Progress-bar geometry — `Linear` is the classic straight track,
/// `Ring` fills clockwise from noon, `Segments` lights discrete blocks.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum BarShape {
    #[default]
    Linear,
    Ring,
    Segments,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Typeface {
    #[default]
    Regular,
    Bold,
    Light,
    Mono,
    Condensed,
    Serif,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Widget {
    pub id: u32,
    pub kind: WidgetKind,
    /// top-left position in canvas px
    pub x: f32,
    pub y: f32,
    /// bounding box (used for hit-test + alignment)
    pub w: f32,
    pub h: f32,
    #[serde(default = "df_font")]
    pub font_size: f32,
    #[serde(default)]
    pub typeface: Typeface,
    #[serde(default = "df_true")]
    pub shadow: bool,
    /// Keep the box fixed as readings gain digits, shrinking the type if needed.
    #[serde(default)]
    pub fit_text: bool,
    #[serde(default = "df_true")]
    pub clock_seconds: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub calendar_panel: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sensor_theme: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor_palette: Option<[[u8; 3]; 3]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clock_12h: bool,
    #[serde(default = "df_color")]
    pub color: [u8; 3],
    #[serde(default = "df_true")]
    pub visible: bool,
    #[serde(default)]
    pub align: Align,
    /// append unit suffix (°C, %, W) for metric widgets
    #[serde(default = "df_true")]
    pub show_unit: bool,
    #[serde(default)]
    pub decimals: u8,
    /// user-typed replacement text (overrides CpuName/GpuName auto values;
    /// blank = use sensor data)
    #[serde(default)]
    pub text_override: String,
    /// render as progress bar instead of text (percent widgets only)
    #[serde(default)]
    pub bar: bool,
    /// bar geometry — straight track or circular ring gauge
    #[serde(default)]
    pub bar_shape: BarShape,
    #[serde(default = "df_true")]
    pub bar_label: bool,
    #[serde(default = "df_bar_bg")]
    pub bar_bg: [u8; 3],
    /// 4-tier fill: [0] <25%, [1] <50%, [2] <75%, [3] >=75%. Deserializer
    /// accepts the OLD single `[r,g,b]` form and broadcasts it to all
    /// tiers, so existing theme JSON keeps working.
    #[serde(default = "df_bar_fills", deserialize_with = "de_bar_fill")]
    pub bar_fill: [[u8; 3]; 4],
    #[serde(default = "df_bar_border")]
    pub bar_border: [u8; 3],
    #[serde(default = "df_true")]
    pub bar_rounded: bool,
    /// bar label shows the real value ("16.3 GB") instead of the
    /// percentage — memory bars only (RamLoad / GpuVramLoad)
    #[serde(default)]
    pub bar_real_value: bool,
    /// bar label appends the total: "16.3 / 32 GB" (needs bar_real_value)
    #[serde(default)]
    pub bar_show_total: bool,
    /// Manual sensor pick: 0 = auto (built-in heuristic), n>0 = the n-th
    /// entry of the category's sensor list (see sensors.rs SensorCat).
    #[serde(default)]
    pub sensor_idx: usize,
    /// History widgets: which CSV metric to plot/average.
    #[serde(default)]
    pub history_metric: crate::usagelog::HistoryMetric,
    /// History widgets: lookback window in minutes.
    #[serde(default = "df_history_minutes")]
    pub history_minutes: u32,
}

fn df_history_minutes() -> u32 {
    15
}

fn df_font() -> f32 {
    48.0
}
fn df_color() -> [u8; 3] {
    [235, 240, 250]
}
fn df_true() -> bool {
    true
}
fn df_bar_bg() -> [u8; 3] {
    [18, 22, 30]
}
/// Escalating green → yellow → orange → red for the default bar tiers
/// (tier 0 keeps the legacy single-fill green).
fn df_bar_fills() -> [[u8; 3]; 4] {
    [
        [90, 200, 140],
        [220, 200, 70],
        [240, 140, 60],
        [235, 70, 70],
    ]
}

/// Accepts both `"bar_fill": [r,g,b]` (legacy single color) and
/// `"bar_fill": [[r,g,b],[r,g,b],[r,g,b],[r,g,b]]` (tiered).
fn de_bar_fill<'de, D>(d: D) -> Result<[[u8; 3]; 4], D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Repr {
        One([u8; 3]),
        Four([[u8; 3]; 4]),
    }
    Ok(match Repr::deserialize(d)? {
        Repr::One(c) => [c; 4],
        Repr::Four(cs) => cs,
    })
}
fn df_bar_border() -> [u8; 3] {
    [70, 76, 92]
}

impl Widget {
    pub fn new(id: u32, kind: WidgetKind) -> Self {
        let font_size = match &kind {
            WidgetKind::CpuTemp | WidgetKind::GpuTemp => 96.0,
            WidgetKind::Clock => 64.0,
            WidgetKind::CpuName | WidgetKind::GpuName => 26.0,
            WidgetKind::HistorySparkline => 28.0,
            WidgetKind::HistoryMinMax => 30.0,
            _ => 40.0,
        };
        let (w, h) = match &kind {
            WidgetKind::CpuName | WidgetKind::GpuName => (560.0, 40.0),
            WidgetKind::CustomText { .. } => (420.0, 60.0),
            WidgetKind::HistorySparkline => (420.0, 140.0),
            WidgetKind::HistoryMinMax => (420.0, 50.0),
            _ => (300.0, 120.0),
        };
        Self {
            id,
            kind,
            x: 60.0,
            y: 60.0,
            w,
            h,
            font_size,
            typeface: Typeface::default(),
            shadow: true,
            fit_text: false,
            clock_seconds: true,
            calendar_panel: false,
            sensor_theme: String::new(),
            sensor_palette: None,
            clock_12h: false,
            color: df_color(),
            visible: true,
            align: Align::Center,
            show_unit: true,
            decimals: 1,
            text_override: String::new(),
            bar: false,
            bar_shape: BarShape::Linear,
            bar_label: true,
            bar_bg: df_bar_bg(),
            bar_fill: df_bar_fills(),
            bar_border: df_bar_border(),
            bar_rounded: true,
            bar_real_value: false,
            bar_show_total: false,
            sensor_idx: 0,
            history_metric: crate::usagelog::HistoryMetric::CpuLoad,
            history_minutes: 15,
        }
    }

    /// value honoring the manual sensor pick (0 = auto heuristic)
    fn val(&self, s: &crate::sensors::SysSample, cat: crate::sensors::SensorCat, auto: f64) -> f64 {
        s.override_value(cat, self.sensor_idx, auto)
    }

    /// 0..1 fraction for progress-bar mode (percent widgets only).
    pub fn bar_percent(&self, s: &crate::sensors::SysSample) -> Option<f64> {
        use crate::sensors::SensorCat::*;
        let v = match self.kind {
            WidgetKind::CpuLoad => self.val(s, CpuLoad, s.cpu_load),
            WidgetKind::GpuLoad => self.val(s, GpuLoad, s.gpu_load),
            WidgetKind::RamLoad => self.val(s, RamLoad, s.ram_load),
            WidgetKind::GpuVramLoad => s.vram_load,
            _ => return None,
        };
        if !s.alive {
            return Some(0.0); // dead feed → empty bar, not a frozen fill
        }
        Some((v / 100.0).clamp(0.0, 1.0))
    }

    /// Tiered fill color for the current bar fraction.
    pub fn bar_color(&self, frac: f64) -> [u8; 3] {
        let i = if frac < 0.25 {
            0
        } else if frac < 0.5 {
            1
        } else if frac < 0.75 {
            2
        } else {
            3
        };
        self.bar_fill[i]
    }

    /// whether this widget kind supports progress-bar mode
    pub fn supports_bar(&self) -> bool {
        matches!(
            self.kind,
            WidgetKind::CpuLoad
                | WidgetKind::GpuLoad
                | WidgetKind::RamLoad
                | WidgetKind::GpuVramLoad
        )
    }

    /// whether the bar label can switch to real units + total —
    /// memory bars only: they are the loads with a meaningful
    /// used/total pair in GB. CPU/GPU load ARE the percentage.
    pub fn supports_bar_totals(&self) -> bool {
        matches!(self.kind, WidgetKind::RamLoad | WidgetKind::GpuVramLoad)
    }

    /// Label drawn inside the bar. Default = the percentage text.
    /// Memory bars can switch to real units ("16.3 GB") and optionally
    /// append the total ("16.3 / 32 GB"). Fill fraction is unaffected —
    /// it is inherently a percentage.
    pub fn bar_text(&self, s: &crate::sensors::SysSample, now_secs: f64) -> String {
        if !self.bar_label {
            return String::new();
        }
        if !self.bar_real_value || !self.supports_bar_totals() {
            return self.text(s, now_secs);
        }
        if !s.alive {
            return "---".into();
        }
        let d = self.decimals as usize;
        let unit = if self.show_unit { " GB" } else { "" };
        let (used, total) = match self.kind {
            WidgetKind::RamLoad => (s.ram_used, s.ram_total),
            WidgetKind::GpuVramLoad => (s.vram_used, s.vram_total),
            _ => return self.text(s, now_secs), // gated above — unreachable
        };
        if self.bar_show_total {
            format!("{:.*} / {:.*}{}", d, used, d, total, unit)
        } else {
            format!("{:.*}{}", d, used, unit)
        }
    }

    /// true when `text()` can never vary frame-to-frame — CustomText and
    /// name widgets pinned by a text_override qualify. Everything that
    /// reads the sensor sample or the clock stays dynamic (headless uses
    /// this to split the scene into a cached static layer + live layer).
    pub fn is_static(&self) -> bool {
        match &self.kind {
            WidgetKind::CustomText { .. } => true,
            WidgetKind::CpuName | WidgetKind::GpuName => !self.text_override.is_empty(),
            _ => false,
        }
    }

    /// Text rendered for a live sample (or a preview sample when editing).
    pub fn text(&self, s: &crate::sensors::SysSample, now_secs: f64) -> String {
        use crate::sensors::SensorCat::*;
        let d = self.decimals as usize;
        // disconnected feed → visible "---" instead of frozen numbers.
        // Clock/CustomText aren't sensor data; a name widget with an
        // override shows user text, not the feed's hardware name.
        if !s.alive {
            match &self.kind {
                WidgetKind::Clock
                | WidgetKind::CustomText { .. }
                | WidgetKind::HistorySparkline
                | WidgetKind::HistoryMinMax => {}
                WidgetKind::CpuName | WidgetKind::GpuName if !self.text_override.is_empty() => {}
                _ => return "---".into(),
            }
        }
        match &self.kind {
            WidgetKind::CpuTemp => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, CpuTemp, s.cpu_tctl),
                    if self.show_unit { "°C" } else { "" }
                )
            }
            WidgetKind::GpuTemp => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, GpuTemp, s.gpu_temp),
                    if self.show_unit { "°C" } else { "" }
                )
            }
            WidgetKind::CpuDieTemp => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, CpuTemp, s.cpu_die),
                    if self.show_unit { "°C" } else { "" }
                )
            }
            WidgetKind::CpuLoad => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, CpuLoad, s.cpu_load),
                    if self.show_unit { "%" } else { "" }
                )
            }
            WidgetKind::GpuLoad => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, GpuLoad, s.gpu_load),
                    if self.show_unit { "%" } else { "" }
                )
            }
            WidgetKind::CpuPower => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, CpuPower, s.cpu_power),
                    if self.show_unit { "W" } else { "" }
                )
            }
            WidgetKind::GpuPower => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, GpuPower, s.gpu_power),
                    if self.show_unit { "W" } else { "" }
                )
            }
            WidgetKind::CpuFan => {
                format!(
                    "{:.0}{}",
                    self.val(s, CpuFan, s.cpu_fan),
                    if self.show_unit { " RPM" } else { "" }
                )
            }
            WidgetKind::PumpFan => {
                format!(
                    "{:.0}{}",
                    self.val(s, CpuFan, s.pump_fan),
                    if self.show_unit { " RPM" } else { "" }
                )
            }
            WidgetKind::GpuFan => {
                format!(
                    "{:.0}{}",
                    self.val(s, GpuFan, s.gpu_fan),
                    if self.show_unit { " RPM" } else { "" }
                )
            }
            WidgetKind::CpuName => {
                if self.text_override.is_empty() {
                    s.cpu_name.clone()
                } else {
                    self.text_override.clone()
                }
            }
            WidgetKind::GpuName => {
                if self.text_override.is_empty() {
                    s.gpu_name.clone()
                } else {
                    self.text_override.clone()
                }
            }
            WidgetKind::RamTotal => {
                format!(
                    "{:.*}{}",
                    d,
                    s.ram_total,
                    if self.show_unit { " GB" } else { "" }
                )
            }
            WidgetKind::RamUsed => {
                if self.bar_show_total {
                    // field reuse: bar_show_total is meaningless on non-bar
                    // widgets, so it doubles as the text widget's
                    // "include total" flag — "16.3 / 31.2 GB"
                    let unit = if self.show_unit { " GB" } else { "" };
                    format!("{:.*} / {:.*}{}", d, s.ram_used, d, s.ram_total, unit)
                } else {
                    format!(
                        "{:.*}{}",
                        d,
                        s.ram_used,
                        if self.show_unit { " GB" } else { "" }
                    )
                }
            }
            WidgetKind::RamFree => {
                format!(
                    "{:.*}{}",
                    d,
                    s.ram_free,
                    if self.show_unit { " GB" } else { "" }
                )
            }
            WidgetKind::RamLoad => {
                format!(
                    "{:.*}{}",
                    d,
                    self.val(s, RamLoad, s.ram_load),
                    if self.show_unit { "%" } else { "" }
                )
            }
            WidgetKind::GpuVramUsed => {
                if self.bar_show_total {
                    let unit = if self.show_unit { " GB" } else { "" };
                    format!("{:.*} / {:.*}{}", d, s.vram_used, d, s.vram_total, unit)
                } else {
                    format!(
                        "{:.*}{}",
                        d,
                        s.vram_used,
                        if self.show_unit { " GB" } else { "" }
                    )
                }
            }
            WidgetKind::GpuVramTotal => {
                format!(
                    "{:.*}{}",
                    d,
                    s.vram_total,
                    if self.show_unit { " GB" } else { "" }
                )
            }
            WidgetKind::GpuVramLoad => {
                format!(
                    "{:.*}{}",
                    d,
                    s.vram_load,
                    if self.show_unit { "%" } else { "" }
                )
            }
            WidgetKind::CpuClock => {
                format!(
                    "{:.0}{}",
                    self.val(s, CpuClock, s.cpu_clock),
                    if self.show_unit { " MHz" } else { "" }
                )
            }
            WidgetKind::GpuCoreClock => {
                format!(
                    "{:.0}{}",
                    self.val(s, GpuClock, s.gpu_core_clock),
                    if self.show_unit { " MHz" } else { "" }
                )
            }
            WidgetKind::GpuMemClock => {
                format!(
                    "{:.0}{}",
                    self.val(s, GpuClock, s.gpu_mem_clock),
                    if self.show_unit { " MHz" } else { "" }
                )
            }
            WidgetKind::Clock => {
                let t = now_secs as u64;
                let (h, m) = ((t / 3600) % 24, (t / 60) % 60);
                let (hour, period) = if self.clock_12h {
                    ((h + 11) % 12 + 1, if h < 12 { " AM" } else { " PM" })
                } else {
                    (h, "")
                };
                let mut time = if self.clock_seconds {
                    format!("{hour:02}:{m:02}:{:02}{period}", t % 60)
                } else {
                    format!("{hour:02}:{m:02}{period}")
                };
                if self.calendar_panel {
                    time.push('\n');
                    time.push_str(&chrono::Local::now().format("%A  /  %d %b %Y").to_string().to_uppercase());
                }
                time
            }
            WidgetKind::CustomText { text } => text.clone(),
            WidgetKind::HistorySparkline => {
                let st = crate::usagelog::history_stats(self.history_metric, self.history_minutes);
                if st.count == 0 {
                    "No data yet".into()
                } else {
                    // Signature also hashes this string; including count and
                    // last value guarantees a redraw whenever new rows land.
                    format!("{:.2}|{:.2}|{:.2}|{}", st.last, st.min, st.max, st.count)
                }
            }
            WidgetKind::HistoryMinMax => {
                let st = crate::usagelog::history_stats(self.history_metric, self.history_minutes);
                if st.count == 0 {
                    "No data yet".into()
                } else {
                    let u = if self.show_unit {
                        self.history_metric.unit()
                    } else {
                        ""
                    };
                    format!(
                        "Min {:.*}{u}  Avg {:.*}{u}  Max {:.*}{u}",
                        d, st.min, d, st.avg, d, st.max
                    )
                }
            }
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        let mut t = Theme {
            name: "Default".into(),
            rotation: 0,
            jpeg_quality: 85,
            background: Background::default(),
            widgets: Vec::new(),
            next_id: 1,
            smart: None,
            preview_page: None,
        };
        let mut w = Widget::new(0, WidgetKind::CpuTemp);
        w.x = 170.0;
        w.y = 170.0;
        w.font_size = 140.0;
        w.w = 300.0;
        w.h = 160.0;
        t.widgets.push(w);
        t.next_id = 1;
        t
    }
}

// ---------- persistence ----------

pub fn themes_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    migrate_config(&base);
    let dir = base.join("ocydash").join("themes");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// One-time move of the old `ocypus-display` config dir to `ocydash`
/// (keeps every saved theme across the rebrand).
fn migrate_config(base: &PathBuf) {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let old = base.join("ocypus-display");
        let new = base.join("ocydash");
        if old.is_dir() && !new.exists() {
            let _ = fs::rename(&old, &new);
        }
    });
}

pub fn list_themes() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(themes_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
                        && p.file_stem()
                            // underscore-prefixed = system channels
                            // (_last.json, _editing.json) — not themes
                            .is_some_and(|n| !n.to_string_lossy().starts_with('_'))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

impl Theme {
    pub fn preview_json(&self, pin: Option<u32>) -> serde_json::Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Draft<'a> {
            #[serde(flatten)]
            theme: &'a Theme,
            #[serde(skip_serializing_if = "Option::is_none")]
            preview_page: Option<u32>,
        }
        serde_json::to_vec(&Draft {
            theme: self,
            preview_page: pin,
        })
    }

    pub fn unique_name(base: &str) -> String {
        let used: Vec<_> = fs::read_dir(themes_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                e.path()
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
            })
            .collect();
        let mut name = sanitize(base);
        if name.trim().is_empty() || name.starts_with('_') {
            name.insert_str(0, "Theme ");
        }
        let mut candidate = name.clone();
        let mut n = 2;
        while used.contains(&candidate.to_lowercase()) {
            candidate = format!("{name} {n}");
            n += 1;
        }
        candidate
    }

    /// Saves the theme JSON after copying any local background media next
    /// to it (`<theme>.<ext>`), so a theme folder is fully self-contained.
    pub fn save(&mut self) -> std::io::Result<PathBuf> {
        let path = themes_dir().join(format!("{}.json", sanitize(&self.name)));
        if self.smart.as_ref().is_some_and(|s| !s.valid()) {
            return Err(std::io::Error::other(
                "Invalid smart rules or page references",
            ));
        }
        if self.name.trim().is_empty() || self.name.starts_with('_') {
            return Err(std::io::Error::other(
                "Choose a non-empty name without a leading underscore",
            ));
        }
        if path.exists()
            && Self::load(&path).is_none_or(|saved| saved.smart.is_some() != self.smart.is_some())
        {
            return Err(std::io::Error::other(
                "Choose a different name to protect the existing theme",
            ));
        }
        if self.smart.is_some()
            && serde_json::to_vec_pretty(self)
                .map_err(std::io::Error::other)?
                .len()
                > 2 * 1024 * 1024
        {
            return Err(std::io::Error::other("Theme exceeds the 2 MiB file limit"));
        }
        self.localize_background();
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        if json.len() > 2 * 1024 * 1024 {
            return Err(std::io::Error::other("Theme exceeds the 2 MiB file limit"));
        }
        write_document(&path, json.as_bytes())?;
        Ok(path)
    }

    /// Copy an existing local background file into the themes dir as
    /// `<theme name>.<ext>`, rewrite the stored path to the copy, and
    /// delete stale `<theme>.*` media left from a previous background
    /// (different type, or background removed entirely).
    fn localize_background(&mut self) {
        let dir = themes_dir();
        let stem = sanitize(&self.name);
        let mut keep: Option<PathBuf> = None;
        if let Background::Image { path } | Background::Video { path, .. } = &mut self.background {
            let src = PathBuf::from(path.as_str());
            let ext = src
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            // only localize sources the user can already read freely —
            // a theme JSON is writable by any same-user process, so an
            // unguarded fs::copy is a privilege-mediated read: pointing
            // `background.path` at an admin-only file exfiltrates it
            // into the user-readable themes dir on the next autosave.
            // Sources outside the user's own tree simply keep their
            // absolute path (still playable — just not self-contained).
            if !ext.is_empty() && user_owned_source(&src) {
                let dst = dir.join(format!("{stem}.{ext}"));
                if src.is_file() && src != dst && fs::copy(&src, &dst).is_ok() {
                    *path = dst.to_string_lossy().into_owned();
                }
                // whatever the (possibly rewritten) path resolves to inside
                // the themes dir is the file we must not orphan-delete
                let cur = PathBuf::from(path.as_str());
                if cur.parent() == Some(dir.as_path()) {
                    keep = Some(cur);
                }
            }
        }
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.filter_map(|e| e.ok()) {
                let p = e.path();
                let same_stem = p.file_stem().map(|s| s == stem.as_str()).unwrap_or(false);
                let is_json = p.extension().map(|x| x == "json").unwrap_or(false);
                if same_stem && !is_json && keep.as_ref() != Some(&p) {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    pub fn load(path: &PathBuf) -> Option<Self> {
        // theme files are same-user writable — cap before reading so a
        // multi-GB planted file can't be slurped on every hot-reload
        if fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 2 * 1024 * 1024 {
            return None;
        }
        let json = fs::read_to_string(path).ok()?;
        Self::parse(&json, path.file_name()? == "_editing.json")
    }

    pub(crate) fn parse(json: &str, preview: bool) -> Option<Self> {
        let mut t: Self = serde_json::from_str(json).ok()?;
        if t.smart.as_ref().is_some_and(|s| !s.valid()) {
            return None;
        }
        if !preview {
            t.preview_page = None;
        }
        t.sanitize();
        Some(t)
    }

    /// Defensive fix-ups on a loaded theme — the JSON lives in %APPDATA%
    /// which any same-user (non-admin) process can write, so treat its
    /// contents as untrusted:
    /// - background media paths must be absolute `X:\`/`X:/` local paths.
    ///   Anything else — UNC/device paths (NTLM-leak via outbound SMB),
    ///   relative paths (CWD-dependent), and every ffmpeg URI scheme
    ///   (lavfi:, http:, pipe:, concat:, subfile:…) — demotes to a plain
    ///   color background. ffmpeg additionally runs with
    ///   `-protocol_whitelist file` as belt-and-suspenders.
    /// - widget box sizes clamped to a sane range so a hostile file can't
    ///   create absurd geometries.
    fn sanitize(&mut self) {
        let hostile_path = |p: &String| {
            let b = p.as_bytes();
            !(b.len() >= 3
                && b[0].is_ascii_alphabetic()
                && b[1] == b':'
                && (b[2] == b'\\' || b[2] == b'/'))
        };
        let demote = match &self.background {
            Background::Image { path } | Background::Video { path, .. } => hostile_path(path),
            _ => false,
        };
        if demote {
            self.background = Background::Color {
                color: [10, 10, 16],
            };
        }
        let additional = self
            .smart
            .iter_mut()
            .flat_map(|s| &mut s.pages)
            .flat_map(|p| &mut p.widgets);
        for w in self.widgets.iter_mut().chain(additional) {
            w.x = w.x.clamp(-4096.0, 16384.0);
            w.y = w.y.clamp(-4096.0, 16384.0);
            w.w = w.w.clamp(0.0, 16384.0);
            w.h = w.h.clamp(0.0, 16384.0);
            w.font_size = w.font_size.clamp(6.0, 400.0);
        }
    }

    pub fn alloc_id(&mut self) -> u32 {
        let mut id = self.next_id;
        while self.widgets.iter().any(|w| w.id == id)
            || self
                .smart
                .iter()
                .flat_map(|s| &s.pages)
                .any(|p| p.widgets.iter().any(|w| w.id == id))
        {
            id = id.wrapping_add(1);
        }
        self.next_id = id.wrapping_add(1);
        id
    }

    /// user-space canvas dims for the current rotation
    pub fn canvas_size(&self) -> (usize, usize) {
        if self.rotation == 90 || self.rotation == 270 {
            (CANVAS_H, CANVAS_W)
        } else {
            (CANVAS_W, CANVAS_H)
        }
    }
}

/// Publish complete JSON so the service cannot observe a truncated save.
pub fn write_document(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!("_draft-{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let written = file.write_all(data);
    drop(file);
    let result = written.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Is `src` somewhere the interactive user can already read without
/// elevation? Used by `localize_background` — copying an admin-only file
/// into the user-readable themes dir would be a privilege-mediated
/// exfiltration via planted theme JSON. Canonicalizing both sides kills
/// symlink/junction/8.3 tricks (`user\link -> C:\Windows` resolves out).
pub(crate) fn user_owned_source(src: &std::path::Path) -> bool {
    let Ok(src) = src.canonicalize() else {
        return false;
    };
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(up) = std::env::var("USERPROFILE") {
        roots.push(PathBuf::from(up));
    }
    roots.push(themes_dir());
    roots.push(std::env::temp_dir());
    roots.iter().any(|r| {
        r.canonicalize()
            .map(|rr| src.starts_with(&rr))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bg_path(t: &Theme) -> String {
        match &t.background {
            Background::Image { path } | Background::Video { path, .. } => path.clone(),
            _ => String::new(),
        }
    }

    #[test]
    fn localize_copies_media_and_cleans_orphans() {
        let tmp = std::env::temp_dir().join(format!("ocydash-test-{}", std::process::id()));
        // safe: tests in this binary run before any threads touch APPDATA
        unsafe { std::env::set_var("APPDATA", &tmp) };
        let media_dir = tmp.join("src");
        fs::create_dir_all(&media_dir).unwrap();
        let gif = media_dir.join("clip.gif");
        let png = media_dir.join("pic.png");
        fs::write(&gif, b"gif").unwrap();
        fs::write(&png, b"png").unwrap();

        // save with a gif → copied + path rewritten
        let mut t = Theme {
            name: "x".into(),
            background: Background::Image {
                path: gif.to_string_lossy().into_owned(),
            },
            ..Default::default()
        };
        t.save().unwrap();
        let kept = themes_dir().join("x.gif");
        assert!(kept.exists());
        assert_eq!(bg_path(&t), kept.to_string_lossy());

        // switch file type → old stem.* orphan removed
        t.background = Background::Image {
            path: png.to_string_lossy().into_owned(),
        };
        t.save().unwrap();
        assert!(themes_dir().join("x.png").exists());
        assert!(!kept.exists());

        // background removed → all stem media cleaned
        t.background = Background::Color { color: [0, 0, 0] };
        t.save().unwrap();
        assert!(!themes_dir().join("x.png").exists());
        assert!(themes_dir().join("x.json").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn legacy_single_bar_fill_broadcasts_to_all_tiers() {
        // pre-tier themes stored "bar_fill":[r,g,b] — must not crash, and
        // the single color fills all 4 slots
        let mut v = serde_json::to_value(Widget::new(1, WidgetKind::CpuLoad)).unwrap();
        v["bar_fill"] = serde_json::json!([10, 20, 30]);
        let w: Widget = serde_json::from_value(v).unwrap();
        assert_eq!(w.bar_fill, [[10, 20, 30]; 4]);
        assert_eq!(w.bar_color(0.9), [10, 20, 30]);
    }

    #[test]
    fn tiered_bar_fill_and_color_selection() {
        let mut v = serde_json::to_value(Widget::new(1, WidgetKind::CpuLoad)).unwrap();
        v["bar_fill"] = serde_json::json!([[1, 1, 1], [2, 2, 2], [3, 3, 3], [4, 4, 4]]);
        let w: Widget = serde_json::from_value(v).unwrap();
        assert_eq!(w.bar_color(0.10), [1, 1, 1]);
        assert_eq!(w.bar_color(0.49), [2, 2, 2]);
        assert_eq!(w.bar_color(0.74), [3, 3, 3]);
        assert_eq!(w.bar_color(1.00), [4, 4, 4]);
    }

    fn mem_sample() -> crate::sensors::SysSample {
        crate::sensors::SysSample {
            alive: true,
            ram_used: 16.3,
            ram_total: 32.0,
            ram_load: 51.0,
            vram_used: 4.9,
            vram_total: 15.6,
            vram_load: 31.4,
            cpu_load: 42.0,
            ..Default::default()
        }
    }

    #[test]
    fn bar_label_defaults_to_percentage() {
        let mut w = Widget::new(1, WidgetKind::RamLoad);
        w.bar = true;
        assert_eq!(w.bar_text(&mem_sample(), 0.0), "51.0%");
    }

    #[test]
    fn bar_label_real_value_and_total() {
        let mut w = Widget::new(1, WidgetKind::RamLoad);
        w.bar = true;
        w.bar_real_value = true;
        assert_eq!(w.bar_text(&mem_sample(), 0.0), "16.3 GB");
        w.bar_show_total = true;
        assert_eq!(w.bar_text(&mem_sample(), 0.0), "16.3 / 32.0 GB");

        let mut v = Widget::new(2, WidgetKind::GpuVramLoad);
        v.bar = true;
        v.bar_real_value = true;
        v.bar_show_total = true;
        assert_eq!(v.bar_text(&mem_sample(), 0.0), "4.9 / 15.6 GB");
    }

    #[test]
    fn bar_label_dead_feed_shows_dashes() {
        let mut w = Widget::new(1, WidgetKind::RamLoad);
        w.bar = true;
        w.bar_real_value = true;
        let dead = crate::sensors::SysSample::default(); // alive = false
        assert_eq!(w.bar_text(&dead, 0.0), "---");
    }

    #[test]
    fn bar_label_cpu_load_ignores_real_value() {
        // CPU load IS the percentage — even if a hand-edited theme sets
        // the flags, the label must stay a percentage
        let mut w = Widget::new(1, WidgetKind::CpuLoad);
        w.bar = true;
        w.bar_real_value = true;
        w.bar_show_total = true;
        assert_eq!(w.bar_text(&mem_sample(), 0.0), "42.0%");
    }

    #[test]
    fn bar_label_flags_default_off_in_old_themes() {
        // pre-1.4 theme JSON has no bar_real_value/bar_show_total keys —
        // serde defaults must keep the percentage behavior
        let v = serde_json::to_value(Widget::new(1, WidgetKind::RamLoad)).unwrap();
        let mut m = v.as_object().unwrap().clone();
        m.remove("bar_real_value");
        m.remove("bar_show_total");
        let w: Widget = serde_json::from_value(serde_json::Value::Object(m)).unwrap();
        assert!(!w.bar_real_value);
        assert!(!w.bar_show_total);
    }
}

/// Path of the last-active theme (`_last.json` stores the theme NAME).
pub fn last_theme_path() -> Option<PathBuf> {
    let f = themes_dir().join("_last.json");
    let json = fs::read_to_string(f).ok()?;
    let name: String = serde_json::from_str(&json).ok()?;
    let p = themes_dir().join(format!("{}.json", sanitize(&name)));
    p.exists().then_some(p)
}

/// Remove a saved theme and every file sharing its stem — the JSON plus
/// whatever localized media Theme::save copied in as <theme>.<ext>.
/// Returns how many files were removed.
pub fn delete_theme_files(path: &PathBuf) -> usize {
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()) else {
        return 0;
    };
    let mut removed = 0;
    if let Ok(rd) = fs::read_dir(themes_dir()) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_file()
                && p.file_stem()
                    .is_some_and(|s| s.to_string_lossy().to_lowercase() == stem)
                && fs::remove_file(&p).is_ok()
            {
                removed += 1;
            }
        }
    }
    removed
}

/// Persist the last-active theme name for the next launch.
pub fn write_last_theme(name: &str) {
    let f = themes_dir().join("_last.json");
    let _ = fs::write(f, serde_json::to_string(name).unwrap_or_default());
}
