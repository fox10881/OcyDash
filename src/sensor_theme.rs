//! Declarative widget artwork. Only Rust drawing operations run in the elevated process.
use super::{Renderer, Rgba, SysSample, Widget};
use crate::theme::WidgetKind;
use serde::Deserialize;
use std::{
    collections::HashMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Instant, SystemTime},
};

const LIMIT: usize = 64 * 1024;
pub fn root() -> PathBuf {
    crate::theme::themes_dir().with_file_name("SensorThemes")
}
pub fn folder(kind: &WidgetKind) -> String {
    match kind {
        WidgetKind::HistoryMinMax => "History-MinMax".into(),
        WidgetKind::CpuDieTemp => "CPU-Die-Temp".into(),
        _ => kind.label().replace(' ', "-"),
    }
}
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && name.trim() == name
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || " -_()".contains(c))
        && !matches!(
            name.to_ascii_uppercase().as_str(),
            "NUL" | "CON" | "PRN" | "AUX"
        )
        && !(name.len() == 4
            && (name.to_ascii_uppercase().starts_with("COM")
                || name.to_ascii_uppercase().starts_with("LPT"))
            && name.chars().last().unwrap().is_numeric())
}
pub fn path(root: &Path, w: &Widget) -> Option<PathBuf> {
    valid_name(&w.sensor_theme).then(|| {
        root.join(folder(&w.kind))
            .join(format!("{}.json", w.sensor_theme))
    })
}
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    fs::File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut buf)?;
    Ok(buf)
}
pub fn list(kind: &WidgetKind) -> Vec<String> {
    let mut out: Vec<_> = fs::read_dir(root().join(folder(kind)))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.extension()?.eq_ignore_ascii_case("json") {
                return None;
            }
            let n = p.file_stem()?.to_str()?;
            valid_name(n).then(|| n.to_owned())
        })
        .collect();
    out.sort();
    out
}
pub fn install() -> io::Result<()> {
    let dir = root();
    fs::create_dir_all(&dir)?;
    match fs::File::create_new(dir.join("README.md")) {
        Ok(mut f) => f.write_all(include_bytes!("../assets/skins/README.md"))?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    if dir.join(".factory-v1").is_file() {
        return Ok(());
    }
    seed(&dir)?;
    fs::write(dir.join(".factory-v1"), b"1")
}
fn seed(root: &Path) -> io::Result<()> {
    for (_, kind) in WidgetKind::ALL {
        let dir = root.join(folder(kind));
        fs::create_dir_all(&dir)?;
        for (name, source) in [
            ("GT Racing", include_str!("../assets/skins/gt.json")),
            ("Minimal", include_str!("../assets/skins/minimal.json")),
            ("Neon", include_str!("../assets/skins/neon.json")),
            ("Gauge", include_str!("../assets/skins/gauge.json")),
            ("GT Clock", include_str!("../assets/skins/clock.json")),
        ] {
            if name == "GT Clock" && !matches!(kind, WidgetKind::Clock) {
                continue;
            }
            if name == "Gauge" && !numeric(kind) {
                continue;
            }
            let file = dir.join(format!("{name}.json"));
            match fs::File::create_new(file) {
                Ok(mut f) => f.write_all(source.as_bytes())?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e),
            }
        }
    }
    Ok(())
}
fn numeric(k: &WidgetKind) -> bool {
    !matches!(
        k,
        WidgetKind::Clock
            | WidgetKind::CpuName
            | WidgetKind::GpuName
            | WidgetKind::CustomText { .. }
            | WidgetKind::HistorySparkline
            | WidgetKind::HistoryMinMax
    )
}
type Palette = [[u8; 3]; 3];
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    version: u8,
    width: f32,
    height: f32,
    palette: Palette,
    #[serde(default)]
    min: f64,
    #[serde(default)]
    max: Option<f64>,
    elements: Vec<Element>,
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Paint {
    Primary,
    Secondary,
    Background,
    Text,
    Dynamic,
    #[serde(untagged)]
    Rgb([u8; 3]),
}
#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Rect,
    Text,
    Bar,
    Segments,
    Ring,
    Slashes,
    History,
}
#[derive(Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum When {
    #[default]
    Always,
    Numeric,
    Split,
    Split12,
    Split24,
    Seconds,
    Chart,
    NotChart,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Element {
    #[serde(rename = "type")]
    shape: Shape,
    // [left, top, width, height] in design coordinates
    bounds: [f32; 4],
    color: Paint,
    #[serde(default)]
    track: Option<Paint>,
    #[serde(default)]
    radius: f32,
    #[serde(default)]
    text: String,
    #[serde(default)]
    size: f32,
    #[serde(default)]
    scale: Option<f32>,
    #[serde(default)]
    count: u8,
    #[serde(default)]
    when: When,
    #[serde(default)]
    mirror: bool,
}
pub fn parse(bytes: &[u8]) -> Result<Design, String> {
    if bytes.len() > LIMIT {
        return Err("Sensor theme exceeds 64 KiB".into());
    }
    let d: Design = serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))
        .map_err(|e| e.to_string())?;
    if d.version != 1
        || !(1.0..=4096.).contains(&d.width)
        || !(1.0..=4096.).contains(&d.height)
        || d.max.is_some_and(|m| m <= d.min)
        || !(1..=64).contains(&d.elements.len())
    {
        return Err("Invalid sensor theme version, dimensions, range or element count".into());
    }
    let mut cost = 0;
    for e in &d.elements {
        let [x, y, w, h] = e.bounds;
        cost += match e.shape {
            Shape::Ring => 16,
            Shape::History => 32,
            Shape::Text => 4,
            _ => 1,
        };
        if x < 0.
            || y < 0.
            || w <= 0.
            || h <= 0.
            || x + w > d.width
            || y + h > d.height
            || !(0.0..=4096.).contains(&e.radius)
            || e.scale.is_some_and(|v| !(0.01..=10.).contains(&v))
            || !(0.0..=1024.).contains(&e.size)
            || e.text.len() > 128
            || e.count > 64
            || cost > 128
        {
            return Err("Invalid sensor theme element or drawing budget exceeded".into());
        }
    }
    Ok(d)
}

type Key = (&'static str, String);
struct FileEntry {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
    design: Option<Rc<Design>>,
    error: String,
}
impl FileEntry {
    fn reload(&mut self) -> bool {
        let stamp = fs::metadata(&self.path)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        self.design = match read(&self.path)
            .map_err(|e| {
                self.stamp = None;
                e.to_string()
            })
            .and_then(|b| parse(&b))
        {
            Ok(d) => Some(Rc::new(d)),
            Err(e) => {
                self.error = e;
                None
            }
        };
        true
    }
}
#[derive(Default)]
pub struct Cache {
    files: HashMap<Key, FileEntry>,
    checked: Option<Instant>,
    tiles: HashMap<u32, Tile>,
    bytes: usize,
}
impl Cache {
    pub fn palette(&mut self, w: &Widget) -> Result<Palette, String> {
        self.get(w).map(|d| d.palette).ok_or_else(|| {
            self.files
                .get(&(w.kind.label(), w.sensor_theme.clone()))
                .map(|entry| entry.error.clone())
                .unwrap_or_else(|| "Invalid filename".into())
        })
    }
    pub fn poll(&mut self, widgets: &[Widget]) -> bool {
        if self.files.is_empty() || self.checked.is_some_and(|t| t.elapsed().as_millis() < 1000) {
            return false;
        }
        self.checked = Some(Instant::now());
        let mut changed = false;
        self.files.retain(|(kind, name), file| {
            let used = widgets
                .iter()
                .any(|w| w.visible && w.kind.label() == *kind && w.sensor_theme == *name);
            if used {
                changed |= file.reload()
            }
            used
        });
        if changed || self.files.is_empty() {
            self.tiles.clear();
            self.bytes = 0;
        }
        changed
    }
    fn get(&mut self, w: &Widget) -> Option<Rc<Design>> {
        let key = (w.kind.label(), w.sensor_theme.clone());
        if let Some(entry) = self.files.get(&key) {
            return entry.design.clone();
        }
        let mut file = FileEntry {
            path: path(&root(), w)?,
            stamp: None,
            design: None,
            error: "File not found".into(),
        };
        file.reload();
        let out = file.design.clone();
        self.files.insert(key, file);
        out
    }
}
struct Tile {
    design: Rc<Design>,
    signature: u64,
    pixels: Vec<u8>,
}

fn maximum(k: &WidgetKind, s: &SysSample) -> f64 {
    use WidgetKind::*;
    match k {
        RamUsed | RamFree | RamTotal => s.ram_total,
        GpuVramUsed | GpuVramTotal => s.vram_total,
        CpuPower => 250.,
        GpuPower => 500.,
        CpuFan | PumpFan | GpuFan => 4000.,
        CpuClock => 6000.,
        GpuCoreClock => 3500.,
        GpuMemClock => 16000.,
        _ => 100.,
    }
}
struct Data<'a> {
    reading: &'a str,
    label: &'static str,
    date: &'a str,
    fraction: f64,
    valid: bool,
    min: f64,
    max: f64,
    total: f64,
}
impl Data<'_> {
    fn expand(&self, template: &str) -> String {
        let (digits, period) = self.reading.split_once(' ').unwrap_or((self.reading, ""));
        let (hours, minutes) = digits.split_once(':').unwrap_or((digits, ""));
        let (value, unit) = self.reading.split_at(
            self.reading
                .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
                .unwrap_or(self.reading.len()),
        );
        let mut result = String::new();
        let mut rest = template;
        while let Some((prefix, tail)) = rest.split_once('{') {
            let Some((key, next)) = tail.split_once('}') else {
                break;
            };
            result.push_str(prefix);
            result.push_str(match key {
                "label" => self.label,
                "reading" | "time" => self.reading,
                "date" => self.date,
                "hours" => hours,
                "minutes" => minutes,
                "period" => period,
                "value" => {
                    if value.is_empty() {
                        self.reading
                    } else {
                        value
                    }
                }
                "unit" => {
                    if value.is_empty() {
                        ""
                    } else {
                        unit
                    }
                }
                "percent" if self.valid => {
                    result.push_str(&format!("{:.0}", self.fraction * 100.));
                    rest = next;
                    continue;
                }
                "min" | "max" | "total" if self.valid => {
                    let n = match key {
                        "min" => self.min,
                        "max" => self.max,
                        _ => self.total,
                    };
                    result.push_str(&format!("{n}"));
                    rest = next;
                    continue;
                }
                _ => "---",
            });
            rest = next;
        }
        result.push_str(rest);
        result
    }
}
impl Renderer {
    pub(super) fn draw_skin(&mut self, w: &Widget, s: &SysSample, now: f64) -> bool {
        use std::hash::{Hash, Hasher};
        let (width, height) = (w.w.round() as usize, w.h.round() as usize);
        if width == 0
            || height == 0
            || width > 2048
            || height > 2048
            || width * height > 640 * 480 * 2
        {
            return false;
        }
        let Some(design) = self.skins.get(w) else {
            return false;
        };
        let clock = matches!(w.kind, WidgetKind::Clock);
        let raw = if clock && !w.calendar_panel {
            let mut style = w.clone();
            style.calendar_panel = true;
            style.text(s, now)
        } else {
            w.text(s, now)
        };
        let (reading, date) = if clock {
            raw.split_once('\n').unwrap_or((&raw, ""))
        } else {
            (raw.as_str(), "")
        };
        let max = design.max.unwrap_or_else(|| maximum(&w.kind, s));
        let total = match w.kind {
            WidgetKind::RamLoad
            | WidgetKind::RamTotal
            | WidgetKind::RamUsed
            | WidgetKind::RamFree => s.ram_total,
            WidgetKind::GpuVramLoad | WidgetKind::GpuVramUsed | WidgetKind::GpuVramTotal => {
                s.vram_total
            }
            _ => max,
        };
        let number = reading
            .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
            .next()
            .and_then(|v| v.parse::<f64>().ok());
        let valid = numeric(&w.kind) && s.alive && number.is_some();
        let fraction = if valid && max > design.min {
            ((number.unwrap() - design.min) / (max - design.min)).clamp(0., 1.)
        } else {
            0.
        };
        let data = Data {
            reading,
            date,
            label: w.kind.label(),
            valid,
            fraction,
            min: design.min,
            max,
            total,
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (
            width,
            height,
            &raw,
            w.font_size.to_bits(),
            w.typeface as u8,
            w.shadow,
            w.color,
            w.sensor_palette,
            w.clock_seconds,
            w.clock_12h,
            max.to_bits(),
            total.to_bits(),
        )
            .hash(&mut hash);
        let signature = hash.finish();
        let mut tile = self.skins.tiles.remove(&w.id).unwrap_or_else(|| Tile {
            design: design.clone(),
            signature,
            pixels: vec![],
        });
        self.skins.bytes -= tile.pixels.len();
        // Draw into a clipped, opaque surface; reuse even over animated backgrounds.
        if tile.pixels.is_empty()
            || !Rc::ptr_eq(&tile.design, &design)
            || signature != tile.signature
            || matches!(w.kind, WidgetKind::HistorySparkline)
        {
            tile.signature = signature;
            tile.design = design.clone();
            tile.pixels.resize(width * height * 4, 0);
            let old = (self.w, self.h);
            (self.w, self.h) = (width, height);
            std::mem::swap(&mut tile.pixels, &mut self.px);
            self.paint_design(&design, &mut w.clone(), &data);
            std::mem::swap(&mut tile.pixels, &mut self.px);
            (self.w, self.h) = old;
        }
        let (x, y) = (w.x.round() as i32, w.y.round() as i32);
        let left = x.max(0);
        let right = x.saturating_add(width as i32).min(self.w as i32);
        if right > left {
            let len = (right - left) as usize * 4;
            for row in y.max(0)..y.saturating_add(height as i32).min(self.h as i32) {
                let src = ((row - y) as usize * width + (left - x) as usize) * 4;
                let dst = (row as usize * self.w + left as usize) * 4;
                self.px[dst..dst + len].copy_from_slice(&tile.pixels[src..src + len]);
            }
        }
        if self.skins.bytes + tile.pixels.len() > 4 * 1024 * 1024 {
            self.skins.tiles.clear();
            self.skins.bytes = 0
        }
        self.skins.bytes += tile.pixels.len();
        self.skins.tiles.insert(w.id, tile);
        true
    }

    fn paint_design(&mut self, d: &Design, w: &mut Widget, data: &Data) {
        let (sx, sy) = (self.w as f32 / d.width, self.h as f32 / d.height);
        let palette = w.sensor_palette.unwrap_or(d.palette);
        let text = w.color;
        let paint = |p| {
            let [r, g, b] = match p {
                Paint::Primary => palette[0],
                Paint::Secondary => palette[1],
                Paint::Background => palette[2],
                Paint::Text => text,
                Paint::Dynamic => palette[usize::from(data.fraction >= 0.75)],
                Paint::Rgb(c) => c,
            };
            Rgba(r, g, b)
        };
        let [r, g, b] = palette[2];
        for pixel in self.px.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[r, g, b, 255])
        }
        let font = w.font_size;
        let chart = matches!(w.kind, WidgetKind::HistorySparkline);
        for e in &d.elements {
            let show = match e.when {
                When::Always => true,
                When::Numeric => numeric(&w.kind),
                When::Chart => chart,
                When::NotChart => !chart,
                When::Split => !w.clock_seconds,
                When::Split12 => !w.clock_seconds && w.clock_12h,
                When::Split24 => !w.clock_seconds && !w.clock_12h,
                When::Seconds => w.clock_seconds,
            };
            if !show {
                continue;
            }
            let [x, y, bw, bh] = e.bounds;
            let (fx, fy, fw, fh) = (x * sx, y * sy, bw * sx, bh * sy);
            let (ix, iy, iw, ih) = (
                fx.round() as i32,
                fy.round() as i32,
                fw.round() as i32,
                fh.round() as i32,
            );
            let radius = (e.radius * sx.min(sy)).round() as i32;
            let c = paint(e.color);
            let track = paint(e.track.unwrap_or(Paint::Background));
            match e.shape {
                Shape::Rect => self.fill_rounded(ix, iy, iw, ih, radius, c),
                Shape::Bar => {
                    self.fill_rounded(ix, iy, iw, ih, radius, track);
                    self.fill_rounded(
                        ix,
                        iy,
                        (fw * data.fraction as f32).round() as i32,
                        ih,
                        radius,
                        c,
                    );
                }
                Shape::Segments => {
                    let count = i32::from(e.count.max(1)).min(iw.max(1));
                    for i in 0..count {
                        let color = if i < (data.fraction * count as f64).round() as i32 {
                            c
                        } else {
                            track
                        };
                        self.fill_rounded(
                            ix + i * iw / count,
                            iy,
                            (iw / count - 2).max(1),
                            ih,
                            radius,
                            color,
                        );
                    }
                }
                Shape::Ring if iw >= 4 && ih >= 4 => {
                    self.draw_ring(ix, iy, iw, ih, data.fraction, track, c)
                }
                Shape::Ring => (),
                Shape::Slashes => {
                    for i in 0..3 {
                        for row in 0..24 {
                            let offset = i as f32 * 15. - row as f32 * 0.4;
                            let start = if e.mirror { 30. - offset } else { 9. + offset };
                            self.fill_rounded(
                                (fx + start * fw / 48.).round() as i32,
                                (fy + row as f32 * fh / 24.).round() as i32,
                                (9. * fw / 48.).round() as i32,
                                (fh / 24.).round().max(1.) as i32,
                                0,
                                c,
                            );
                        }
                    }
                }
                Shape::History if chart => {
                    (w.x, w.y, w.w, w.h) = (fx, fy, fw, fh);
                    w.color = [c.0, c.1, c.2];
                    w.bar_bg = palette[2];
                    w.bar_border = palette[0];
                    self.draw_history_sparkline(w);
                }
                Shape::History => (),
                Shape::Text => {
                    let label = data.expand(&e.text);
                    if label.is_empty() {
                        continue;
                    }
                    let size = if e.size > 0. { e.size } else { font };
                    w.font_size = (size * e.scale.unwrap_or(1.) * sx.min(sy)).min(400.);
                    let lay = self.fitted(&label, w, fw, fh);
                    let left = fx + (fw - lay.tw) / 2. - lay.min_x;
                    let top = fy + (fh - lay.th) / 2. - lay.min_y;
                    if w.shadow {
                        self.draw_layout(&lay, left + 2., top + 2., Rgba(0, 0, 0))
                    }
                    self.draw_layout(&lay, left, top, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bind(r: &mut Renderer, w: &Widget, path: PathBuf, bytes: &[u8]) {
        r.skins.files.insert(
            (w.kind.label(), w.sensor_theme.clone()),
            FileEntry {
                path,
                stamp: None,
                design: Some(Rc::new(parse(bytes).unwrap())),
                error: String::new(),
            },
        );
    }
    #[test]
    fn clock_pixels_match_legacy() {
        let mut r = Renderer::new(640, 289);
        let mut w = Widget::new(1, WidgetKind::Clock);
        (w.x, w.y, w.w, w.h) = (0., 0., 640., 289.);
        w.font_size = 164.;
        w.calendar_panel = true;
        w.sensor_theme = "GT Clock".into();
        bind(
            &mut r,
            &w,
            PathBuf::new(),
            include_bytes!("../assets/skins/clock.json"),
        );
        let s = SysSample::default();
        for (seconds, ampm) in [(false, false), (true, false), (false, true), (true, true)] {
            w.clock_seconds = seconds;
            w.clock_12h = ampm;
            let raw = w.text(&s, 53100.);
            let (time, date) = raw.split_once('\n').unwrap();
            r.draw_calendar_panel(&w, time, date);
            let expected = r.px.clone();
            assert!(r.draw_skin(&w, &s, 53100.));
            assert_eq!(
                r.px.iter().zip(&expected).filter(|(a, b)| a != b).count(),
                0
            );
        }
    }
    #[test]
    fn reload_repaints_and_falls_back() {
        let mut r = Renderer::new(300, 120);
        let mut w = Widget::new(2, WidgetKind::CpuTemp);
        (w.x, w.y) = (0., 0.);
        w.sensor_theme = "Test".into();
        let s = SysSample {
            alive: true,
            cpu_tctl: 55.,
            ..Default::default()
        };
        let file = std::env::temp_dir().join(format!("ocydash-art-{}.json", std::process::id()));
        let gt = include_bytes!("../assets/skins/gt.json");
        bind(&mut r, &w, file.clone(), gt);
        assert!(r.draw_skin(&w, &s, 0.));
        let before = r.px.clone();
        r.px.fill(0);
        assert!(r.draw_skin(&w, &s, 1.));
        assert!(before == r.px);
        fs::write(&file, include_bytes!("../assets/skins/gauge.json")).unwrap();
        assert!(r.skins.poll(std::slice::from_ref(&w)));
        assert!(r.draw_skin(&w, &s, 1.));
        assert!(before != r.px);
        for bytes in [&b"broken"[..], &gt[..]] {
            fs::write(&file, bytes).unwrap();
            r.skins.checked = None;
            assert!(r.skins.poll(std::slice::from_ref(&w)));
            assert_eq!(r.draw_skin(&w, &s, 1.), bytes == gt);
        }
        fs::remove_file(file).unwrap();
        r.skins.checked = None;
        assert!(r.skins.poll(std::slice::from_ref(&w)));
        assert!(!r.draw_skin(&w, &s, 1.));
    }
    #[test]
    fn factory_designs_are_valid_and_independent() {
        let root = std::env::temp_dir().join(format!("ocydash-skins-{}", std::process::id()));
        seed(&root).unwrap();
        let mut r = Renderer::new(640, 480);
        let s = SysSample {
            alive: true,
            cpu_tctl: 65.,
            ram_used: 16.,
            ram_total: 32.,
            vram_total: 16.,
            ..Default::default()
        };
        for (_, kind) in WidgetKind::ALL {
            let dir = root.join(folder(kind));
            let files = fs::read_dir(dir)
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(files.len() >= 3);
            for file in files {
                let mut w = Widget::new(5, kind.clone());
                w.sensor_theme = file.path().file_stem().unwrap().to_str().unwrap().into();
                bind(&mut r, &w, file.path(), &fs::read(file.path()).unwrap());
                assert!(r.skins.palette(&w).is_ok());
                r.px.fill(0);
                assert!(r.draw_skin(&w, &s, 12345.));
                assert!(r.px.chunks_exact(4).any(|p| p[3] == 255));
                assert!(r.skins.bytes <= 4 * 1024 * 1024);
            }
        }
        let file = root.join("CPU-Temp/GT Racing.json");
        fs::write(&file, b"custom").unwrap();
        seed(&root).unwrap();
        assert_eq!(fs::read(file).unwrap(), b"custom");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rejects_unsafe_files() {
        for name in ["", "..", "../x", "C:x", "a\\b", "NUL", "x."] {
            assert!(!valid_name(name));
        }
        assert!(parse(br#"{"version":1,"width":0,"height":1,"elements":[]}"#).is_err());
        assert!(parse(&vec![0; LIMIT + 1]).is_err());
    }
}
