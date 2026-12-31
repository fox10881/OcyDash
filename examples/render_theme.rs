// Offline theme renderer — renders a theme JSON exactly as the panel
// pipeline would (same cosmic-text shaping, same bar renderer, same
// JPEG encoder) into a JPEG file for design iteration.
//
//   cargo run --example render_theme -- path\to\theme.json out.jpg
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

#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/background.rs"]
mod background;
#[path = "../src/render.rs"]
mod render;

use std::sync::Arc;

fn demo_sample() -> sensors::SysSample {
    let arc = |v: Vec<(&str, f64)>| Arc::new(v.into_iter().map(|(s, x)| (s.to_string(), x)).collect());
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
        eprintln!("usage: cargo run --example render_theme -- <theme.json> <out.jpg>");
        std::process::exit(2);
    };

    let json = std::fs::read_to_string(&theme_path).unwrap_or_else(|e| {
        eprintln!("read {theme_path}: {e}");
        std::process::exit(1);
    });
    let t: theme::Theme = serde_json::from_str(&json).unwrap_or_else(|e| {
        eprintln!("parse {theme_path}: {e}");
        std::process::exit(1);
    });

    let (cw, ch) = t.canvas_size();
    let mut bg = background::BgEngine::new(cw, ch);
    bg.set(&t.background);
    let mut r = render::Renderer::new(cw, ch);
    let sample = demo_sample();
    // clock widgets show this fixed time: 21:47:36
    let now = 21.0 * 3600.0 + 47.0 * 60.0 + 36.0;
    r.draw_layered(&t, &mut bg, &sample, now, true);

    let mut jpg = Vec::new();
    if !r.encode_jpeg(90, &r.px.clone(), cw, ch, &mut jpg) {
        eprintln!("jpeg encode failed");
        std::process::exit(1);
    }
    std::fs::write(&out_path, &jpg).unwrap_or_else(|e| {
        eprintln!("write {out_path}: {e}");
        std::process::exit(1);
    });
    println!("{out_path}: {} KB ({}x{})", jpg.len() / 1024, cw, ch);
}
