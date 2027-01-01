// Offline theme renderer — renders a theme JSON exactly as the panel
// pipeline would (same cosmic-text shaping, same bar renderer, same
// JPEG encoder) into a JPEG file for design iteration.
//
//   cargo run --example render_theme -- path\to\theme.json out.jpg [full|dead|load=0..100]
//
// The sensor sample is synthetic but realistic (mid-load values so
// tiered bar colors show). Rotation is NOT applied — the output is
// the orientation-corrected user space, same as the editor preview.

// ---- stub the crate modules the real sources reference ----
#[allow(dead_code)]
mod sensors {
    use std::sync::Arc;

    #[derive(Debug, Default, Clone)]
    pub struct SysSample {
        pub alive: bool,
        pub cpu_tctl: f64,
        pub cpu_die: f64,
        pub cpu_load: f64,
        pub cpu_power: f64,
        pub cpu_ccd1: f64,
        pub gpu_temp: f64,
        pub gpu_load: f64,
        pub gpu_power: f64,
        pub cpu_fan: f64,
        pub pump_fan: f64,
        pub gpu_fan: f64,
        pub cpu_name: String,
        pub gpu_name: String,
        pub ram_total: f64,
        pub ram_used: f64,
        pub ram_free: f64,
        pub ram_load: f64,
        pub vram_used: f64,
        pub vram_total: f64,
        pub vram_load: f64,
        pub cpu_clock: f64,
        pub gpu_core_clock: f64,
        pub gpu_mem_clock: f64,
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

    pub fn slog(_message: &str) {}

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
        pub fn override_value(&self, cat: SensorCat, idx: usize, auto: f64) -> f64 {
            if idx == 0 {
                return auto;
            }
            self.sensor_list(cat)
                .get(idx - 1)
                .map(|e| e.1)
                .unwrap_or(auto)
        }
        pub fn smart_loads(&self) -> [Option<f64>; 2] {
            if !self.alive {
                return [None, None];
            }
            [Some(self.cpu_load), Some(self.gpu_load)]
        }
    }
}

#[allow(dead_code)]
mod protocol {
    pub const JPEG_MAX_KB: usize = 80;
}

#[allow(dead_code)]
mod deps {
    use std::path::PathBuf;
    pub fn resolve(_rels: &[&str]) -> Option<PathBuf> {
        None // color backgrounds never hit this; video/ffmpeg out of scope
    }
}

#[allow(dead_code)]
mod job {
    pub fn protect(_pid: u32) {}
}

#[path = "../src/background.rs"]
mod background;
#[path = "../src/usagelog.rs"]
#[allow(dead_code)]
mod usagelog;
#[path = "../src/sysctx.rs"]
#[allow(dead_code)]
mod sysctx;
#[path = "../src/render.rs"]
mod render;
#[path = "../src/theme.rs"]
mod theme;

use std::sync::Arc;

fn demo_sample() -> sensors::SysSample {
    let arc =
        |v: Vec<(&str, f64)>| Arc::new(v.into_iter().map(|(s, x)| (s.to_string(), x)).collect());
    sensors::SysSample {
        alive: true,
        cpu_tctl: 52.4,
        cpu_die: 50.1,
        cpu_load: 34.0,
        cpu_power: 68.2,
        cpu_ccd1: 51.0,
        gpu_temp: 58.1,
        gpu_load: 62.0,
        gpu_power: 194.6,
        cpu_fan: 1450.0,
        pump_fan: 7031.0,
        gpu_fan: 1240.0,
        cpu_name: "AMD Ryzen 7 9800X3D".into(),
        gpu_name: "NVIDIA GeForce RTX 5070 Ti".into(),
        ram_total: 31.2,
        ram_used: 16.3,
        ram_free: 14.9,
        ram_load: 52.3,
        vram_used: 6.7,
        vram_total: 15.6,
        vram_load: 43.0,
        cpu_clock: 5016.0,
        gpu_core_clock: 2535.0,
        gpu_mem_clock: 1750.0,
        cpu_temps: arc(vec![]),
        cpu_loads: arc(vec![]),
        cpu_powers: arc(vec![]),
        cpu_fans: arc(vec![]),
        gpu_temps: arc(vec![]),
        gpu_loads: arc(vec![]),
        gpu_powers: arc(vec![]),
        gpu_fans: arc(vec![]),
        ram_loads: arc(vec![]),
        cpu_clocks: arc(vec![]),
        gpu_clocks: arc(vec![]),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(theme_path), Some(out_path)) = (args.next(), args.next()) else {
        eprintln!(
            "usage: cargo run --example render_theme -- <theme.json> <out.jpg> [full|dead|load=0..100]"
        );
        std::process::exit(2);
    };

    let json = std::fs::read_to_string(&theme_path).unwrap_or_else(|e| {
        eprintln!("read {theme_path}: {e}");
        std::process::exit(1);
    });
    let mut t: theme::Theme = serde_json::from_str(&json).unwrap_or_else(|e| {
        eprintln!("parse {theme_path}: {e}");
        std::process::exit(1);
    });

    // Gallery templates keep their image alongside the JSON. Installed
    // copies use absolute paths and the normal Theme::load validation.
    if let theme::Background::Image { path } = &mut t.background
        && std::path::Path::new(path).is_relative()
    {
        *path = std::path::Path::new(&theme_path)
            .with_file_name(&*path)
            .to_string_lossy()
            .into_owned();
    }
    let (cw, ch) = t.canvas_size();
    let mut bg = background::BgEngine::new(cw, ch);
    bg.set(&t.background);
    let mut r = render::Renderer::new(cw, ch);
    if let Some(error) = &bg.err {
        eprintln!("background: {error}");
        std::process::exit(1);
    }
    let sample = match args.next().as_deref() {
        Some("dead") => sensors::SysSample::default(),
        Some("full") => full_sample(),
        None => demo_sample(),
        Some(arg) => match arg.strip_prefix("load=").and_then(|s| s.parse::<u8>().ok()) {
            Some(percent @ 0..=100) => load_sample(percent),
            _ => {
                eprintln!("unknown sample {arg}, expected full, dead or load=0..100");
                std::process::exit(2);
            }
        },
    };
    // clock widgets show this fixed time: 21:47:36
    let now = 21.0 * 3600.0 + 47.0 * 60.0 + 36.0;
    r.draw_layered(&t.widgets, &mut bg, &sample, now, true);

    let mut jpg = Vec::new();
    if !r.encode_jpeg(t.jpeg_quality.clamp(40, 100), &r.px, cw, ch, &mut jpg) {
        eprintln!("jpeg encode failed");
        std::process::exit(1);
    }
    std::fs::write(&out_path, &jpg).unwrap_or_else(|e| {
        eprintln!("write {out_path}: {e}");
        std::process::exit(1);
    });
    println!("{out_path}: {} KB ({}x{})", jpg.len() / 1024, cw, ch);
}

fn load_sample(percent: u8) -> sensors::SysSample {
    let mut s = demo_sample();
    let pct = f64::from(percent);
    s.cpu_load = pct;
    s.gpu_load = pct;
    s.ram_load = pct;
    s.vram_load = pct;
    s.ram_used = s.ram_total * pct / 100.0;
    s.ram_free = s.ram_total - s.ram_used;
    s.vram_used = s.vram_total * pct / 100.0;
    s
}

fn full_sample() -> sensors::SysSample {
    sensors::SysSample {
        cpu_tctl: 100.0,
        gpu_temp: 100.0,
        cpu_power: 250.0,
        gpu_power: 500.0,
        cpu_load: 100.0,
        gpu_load: 100.0,
        ram_load: 100.0,
        vram_load: 100.0,
        ram_used: 128.0,
        ram_total: 128.0,
        vram_used: 24.0,
        vram_total: 24.0,
        ..demo_sample()
    }
}

#[cfg(test)]
#[path = "../src/gallery.rs"]
mod gallery;
#[cfg(test)]
#[path = "../src/presets.rs"]
mod presets;

// A desktop decoder accepts 4:4:4 too, so a decoded pixel comparison
// cannot detect a change to the LCD's required sampling factors.
#[cfg(test)]
fn assert_panel_jpeg(jpeg: &[u8]) {
    assert!(jpeg.len() <= protocol::JPEG_MAX_KB * 1024);
    let start = jpeg
        .windows(2)
        .position(|m| m == [0xff, 0xc0])
        .expect("baseline JPEG");
    let sof = &jpeg[start..];
    assert_eq!(
        &sof[4..10],
        &[8, 1, 224, 2, 128, 3],
        "8-bit 640×480, three components"
    );
    assert_eq!(
        [sof[11], sof[14], sof[17]],
        [0x22, 0x11, 0x11],
        "LCD requires 4:2:0"
    );
}

#[test]
fn panel_sampling_is_independent_of_quality() {
    let r = render::Renderer::new(640, 480);
    let mut jpeg = Vec::new();
    // A flat frame stays below the size limit even at quality 100.
    for quality in [40, 85, 89, 90, 92, 100] {
        assert!(r.encode_jpeg(quality, &r.px, 640, 480, &mut jpeg));
        assert_panel_jpeg(&jpeg);
    }
}

#[test]
fn gallery_round_trip() {
    let dir = std::env::temp_dir().join(format!("ocydash-gallery-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let mut renderer = render::Renderer::new(640, 480);
    for preset in presets::GALLERY {
        let path = preset.create(&dir, 180).unwrap();
        let t = theme::Theme::load(&path).unwrap();
        assert_eq!(t.name, preset.name);
        assert_eq!(t.rotation, 180);
        assert_eq!(t.canvas_size(), (640, 480));
        let other = preset.create(&dir, 0).unwrap();
        assert_ne!(path, other);
        assert_eq!(theme::Theme::load(&other).unwrap().rotation, 0);
        let mut bg = background::BgEngine::new(640, 480);
        bg.set(&t.background);
        assert!(bg.err.is_none(), "{:?}", bg.err);
        let preview = image::load_from_memory(preset.preview).unwrap();
        assert_eq!((preview.width(), preview.height()), (640, 480));
        check_load_colors(&t, &mut renderer, &mut bg);
        for (idx, sample) in [demo_sample(), full_sample(), sensors::SysSample::default()]
            .iter()
            .enumerate()
        {
            let now = 78456.0;
            assert!(renderer.draw(&t.widgets, &mut bg, sample, now).is_empty());
            let editor = renderer.px.clone();
            assert!(
                renderer
                    .draw_layered(&t.widgets, &mut bg, sample, now, idx == 0)
                    .is_empty()
            );
            assert!(
                editor == renderer.px,
                "{} editor / service mismatch",
                t.name
            );
            let mut rotated = Vec::new();
            let (w, h) = render::rotate_rgba_into(&editor, 640, 480, t.rotation, &mut rotated);
            let mut jpeg = Vec::new();
            assert!(renderer.encode_jpeg(t.jpeg_quality, &rotated, w, h, &mut jpeg));
            assert_panel_jpeg(&jpeg);
            let panel = image::load_from_memory(&jpeg)
                .unwrap()
                .rotate180()
                .to_rgba8();
            let error: u64 = panel
                .iter()
                .zip(&editor)
                .map(|(x, y)| x.abs_diff(*y) as u64)
                .sum();
            assert!(
                error < 5 * editor.len() as u64,
                "{} JPEG distortion",
                t.name
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
fn check_load_colors(t: &theme::Theme, r: &mut render::Renderer, bg: &mut background::BgEngine) {
    let bars: Vec<_> = t.widgets.iter().filter(|w| w.visible && w.bar).collect();
    assert!(!bars.is_empty(), "{} needs a load indicator", t.name);
    for w in &bars {
        let colors: std::collections::HashSet<_> = w.bar_fill.iter().collect();
        assert_eq!(
            colors.len(),
            4,
            "{} widget {} needs four colors",
            t.name,
            w.id
        );
    }
    for (pct, tier) in [
        (24, 0),
        (25, 1),
        (49, 1),
        (50, 2),
        (74, 2),
        (75, 3),
        (100, 3),
    ] {
        r.draw_layered(&t.widgets, bg, &load_sample(pct), 0.0, pct == 24);
        for w in &bars {
            // Probe inside the first filled segment, away from antialiased edges.
            let (x, y) = if w.bar_shape == theme::BarShape::Ring {
                (w.x + w.w * 0.5 + 2.0, w.y + w.h * 0.045)
            } else {
                (w.x + 4.0, w.y + w.h * 0.5)
            };
            let i = (y as usize * r.w + x as usize) * 4;
            assert_eq!(
                &r.px[i..i + 3],
                w.bar_fill[tier],
                "{} widget {} at {}%",
                t.name,
                w.id,
                pct
            );
        }
    }
}
