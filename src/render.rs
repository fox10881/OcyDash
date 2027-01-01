//! Scene renderer — composites background canvas + widget texts into an
//! RGBA buffer in *user space* (orientation-corrected), then rotates the
//! final buffer into the panel's native 640x480 for JPEG encoding.
//!
//! Text is shaped with cosmic-text (rustybuzz + swash): full RTL and
//! Arabic ligature support, plus automatic fallback to every installed
//! system font (Segoe UI / Tahoma cover Arabic on Windows).
//! Widgets are centered on their real ink bounding box — not the font's
//! line metrics — so text always sits exactly inside its box.

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Wrap,
};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

use crate::background::BgEngine;
use crate::protocol::JPEG_MAX_KB;
use crate::sensors::SysSample;
use crate::theme::{Align, BarShape, Typeface, Widget};

#[derive(Clone, Copy)]
pub struct Rgba(pub u8, pub u8, pub u8);

#[path = "sensor_theme.rs"]
pub mod skins;

/// A shaped string: per-glyph image positions + the union ink bounds.
struct TextLayout {
    /// (image_x, image_y, cache_key) in layout space
    glyphs: Vec<(i32, i32, CacheKey)>,
    min_x: f32,
    min_y: f32,
    /// ink width / height
    tw: f32,
    th: f32,
}

pub struct Renderer {
    pub w: usize,
    pub h: usize,
    font_system: FontSystem,
    swash: SwashCache,
    pub px: Vec<u8>,
    /// cached base composite — bg + static widgets — so steady-state
    /// frames memcpy this instead of re-shaping every label (~RAM for CPU)
    base_px: Vec<u8>,
    pub skins: skins::Cache,
}

/// Build the font system from a CURATED font list instead of the whole
/// Windows font directory — `load_system_fonts()` parses ~2000 faces and
/// costs tens of MB of RSS; this list covers Latin, Arabic (Tahoma/Segoe
/// UI/Nirmala), CJK (YaHei) and emoji at a fraction of that.
fn build_font_system() -> FontSystem {
    const FONTS: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\segoeuil.ttf",
        r"C:\Windows\Fonts\consolab.ttf",
        r"C:\Windows\Fonts\impact.ttf",
        r"C:\Windows\Fonts\georgia.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
        r"C:\Windows\Fonts\tahomabd.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\cour.ttf",
        r"C:\Windows\Fonts\times.ttf",
        r"C:\Windows\Fonts\Nirmala.ttf",
        r"C:\Windows\Fonts\NirmalaB.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\seguiemj.ttf",
    ];
    let mut db = fontdb::Database::new();
    for f in FONTS {
        let p = std::path::PathBuf::from(f);
        if p.exists() {
            // Source::File keeps the DB entry path-only — font bytes are
            // read lazily the first time the face is actually used
            db.load_font_source(fontdb::Source::File(p));
        }
    }
    if db.is_empty() {
        db.load_system_fonts();
    }
    db.set_sans_serif_family("Segoe UI");
    db.set_serif_family("Times New Roman");
    db.set_monospace_family("Courier New");
    FontSystem::new_with_locale_and_db("en-US".into(), db)
}

impl Renderer {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            font_system: build_font_system(),
            swash: SwashCache::new(),
            px: vec![0; w * h * 4],
            base_px: vec![0; w * h * 4],
            skins: Default::default(),
        }
    }

    pub fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        self.px = vec![0; w * h * 4];
        self.base_px = vec![0; w * h * 4];
    }

    /// Shape `txt` at `px` and compute real ink bounds + glyph placements.
    fn layout(&mut self, txt: &str, px: f32, face: Typeface) -> TextLayout {
        use cosmic_text::Weight;
        let (family, weight) = match face {
            Typeface::Regular => (Family::SansSerif, Weight::NORMAL),
            Typeface::Bold => (Family::SansSerif, Weight::BOLD),
            Typeface::Light => (Family::SansSerif, Weight::LIGHT),
            Typeface::Mono => (Family::Name("Consolas"), Weight::BOLD),
            Typeface::Condensed => (Family::Name("Impact"), Weight::NORMAL),
            Typeface::Serif => (Family::Name("Georgia"), Weight::NORMAL),
        };
        let mut buffer = Buffer::new(&mut self.font_system, Metrics::new(px, px * 1.2));
        {
            let mut b = buffer.borrow_with(&mut self.font_system);
            b.set_size(Some(8192.0), Some(8192.0));
            b.set_wrap(Wrap::None);
            b.set_text(
                txt,
                &Attrs::new().family(family).weight(weight),
                Shaping::Advanced,
                None,
            );
        }
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut glyphs = Vec::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for run in buffer.layout_runs() {
            for g in run.glyphs {
                let phys = g.physical((0.0, run.line_y), 1.0);
                if let Some(img) = self
                    .swash
                    .get_image(&mut self.font_system, phys.cache_key)
                    .as_ref()
                {
                    let ix = phys.x + img.placement.left;
                    let iy = phys.y - img.placement.top;
                    min_x = min_x.min(ix as f32);
                    min_y = min_y.min(iy as f32);
                    max_x = max_x.max(ix as f32 + img.placement.width as f32);
                    max_y = max_y.max(iy as f32 + img.placement.height as f32);
                    glyphs.push((ix, iy, phys.cache_key));
                }
            }
        }
        if glyphs.is_empty() {
            return TextLayout {
                glyphs,
                min_x: 0.0,
                min_y: 0.0,
                tw: 0.0,
                th: 0.0,
            };
        }
        TextLayout {
            glyphs,
            min_x,
            min_y,
            tw: max_x - min_x,
            th: max_y - min_y,
        }
    }

    /// Ink size (w,h) of `s` at `px` — used to scale font to a resized box.
    pub fn text_size(&mut self, s: &str, px: f32, face: Typeface) -> (f32, f32) {
        let l = self.layout(s, px, face);
        (l.tw, l.th)
    }

    // Scale from actual ink bounds. Whole-pixel steps keep the glyph cache
    // bounded when readings change, including during long headless runs.
    fn fitted(&mut self, text: &str, w: &Widget, width: f32, height: f32) -> TextLayout {
        let mut px = w.font_size.max(6.0);
        let mut lay = self.layout(text, px, w.typeface);
        while (lay.tw > width || lay.th > height) && px > 6.0 {
            let ratio = (width / lay.tw.max(1.0)).min(height / lay.th.max(1.0));
            px = (px * ratio).floor().min(px - 1.0).max(6.0);
            lay = self.layout(text, px, w.typeface);
        }
        lay
    }

    fn blit_glyph(&mut self, x: i32, y: i32, key: CacheKey, c: Rgba) {
        let img = match self.swash.get_image(&mut self.font_system, key).as_ref() {
            Some(i) => i,
            None => return,
        };
        let (pw, ph) = (img.placement.width as i32, img.placement.height as i32);
        match img.content {
            SwashContent::Mask => {
                let mut i = 0usize;
                for gy in 0..ph {
                    let dy = y + gy;
                    if dy < 0 || dy >= self.h as i32 {
                        i += pw as usize;
                        continue;
                    }
                    for gx in 0..pw {
                        let a = img.data[i] as u32;
                        i += 1;
                        let dx = x + gx;
                        if a == 0 || dx < 0 || dx >= self.w as i32 {
                            continue;
                        }
                        let di = ((dy as usize) * self.w + dx as usize) * 4;
                        let inv = 255 - a;
                        self.px[di] = ((c.0 as u32 * a + self.px[di] as u32 * inv) / 255) as u8;
                        self.px[di + 1] =
                            ((c.1 as u32 * a + self.px[di + 1] as u32 * inv) / 255) as u8;
                        self.px[di + 2] =
                            ((c.2 as u32 * a + self.px[di + 2] as u32 * inv) / 255) as u8;
                        self.px[di + 3] = 255;
                    }
                }
            }
            SwashContent::Color => {
                let mut i = 0usize;
                for gy in 0..ph {
                    let dy = y + gy;
                    if dy < 0 || dy >= self.h as i32 {
                        i += pw as usize * 4;
                        continue;
                    }
                    for gx in 0..pw {
                        let (r, g, b, a) = (
                            img.data[i] as u32,
                            img.data[i + 1] as u32,
                            img.data[i + 2] as u32,
                            img.data[i + 3] as u32,
                        );
                        i += 4;
                        let dx = x + gx;
                        if a == 0 || dx < 0 || dx >= self.w as i32 {
                            continue;
                        }
                        let di = ((dy as usize) * self.w + dx as usize) * 4;
                        let inv = 255 - a;
                        self.px[di] = ((r * a + self.px[di] as u32 * inv) / 255) as u8;
                        self.px[di + 1] = ((g * a + self.px[di + 1] as u32 * inv) / 255) as u8;
                        self.px[di + 2] = ((b * a + self.px[di + 2] as u32 * inv) / 255) as u8;
                        self.px[di + 3] = 255;
                    }
                }
            }
            _ => {}
        }
    }

    fn draw_layout(&mut self, l: &TextLayout, x: f32, y: f32, c: Rgba) {
        for &(gx, gy, key) in &l.glyphs {
            self.blit_glyph((x + gx as f32) as i32, (y + gy as f32) as i32, key, c);
        }
    }

    /// Horizontal inset of a rounded-rect edge at row `dy` (top/bottom arcs).
    fn row_inset(dy: i32, h: i32, r: i32) -> i32 {
        if r <= 0 {
            return 0;
        }
        let t = if dy < r {
            (r - dy) as f64
        } else if dy > h - r - 1 {
            (dy - (h - r - 1)) as f64
        } else {
            return 0;
        };
        (r as f64 - (r as f64 * r as f64 - t * t).sqrt()).ceil() as i32
    }

    /// Paint one horizontal span on scanline `yy`.
    fn fill_row(&mut self, yy: i32, x0: i32, x1: i32, c: Rgba) {
        if yy < 0 || yy >= self.h as i32 {
            return;
        }
        let x0 = x0.max(0);
        let x1 = x1.min(self.w as i32);
        for xx in x0..x1 {
            let i = ((yy as usize) * self.w + xx as usize) * 4;
            self.px[i] = c.0;
            self.px[i + 1] = c.1;
            self.px[i + 2] = c.2;
            self.px[i + 3] = 255;
        }
    }

    /// Filled (optionally rounded) rectangle — span-based, cheap.
    fn fill_rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgba) {
        if w <= 0 || h <= 0 {
            return;
        }
        let r = r.min(w / 2).min(h / 2).max(0);
        for dy in 0..h {
            let inset = Self::row_inset(dy, h, r);
            self.fill_row(y + dy, x + inset, x + w - inset, c);
        }
    }

    /// Single shared progress-bar renderer for every bar widget.
    ///
    /// Per scanline the track's rounded shape is the mask that decides the
    /// fill's LEFT edge (so a tiny fill hugs the track's left cap and can
    /// never poke a corner outside it), while the fill's RIGHT edge is its
    /// own pill arc — `fill_radius = (h/2).min(fill_w/2)` — until the tip
    /// reaches the track's right cap zone, where the mask takes over so a
    /// 100% fill covers the track end-to-end.
    fn draw_progress_bar(
        &mut self,
        bx: i32,
        by: i32,
        bw: i32,
        bh: i32,
        frac: f64,
        border: Rgba,
        bg: Rgba,
        fill: Rgba,
        rounded: bool,
    ) {
        if bw < 4 || bh < 4 {
            return;
        }
        let r = if rounded { bh / 2 } else { 0 };
        // 1px border ring
        self.fill_rounded(bx, by, bw, bh, r, border);

        let (ix, iy, iw, ih) = (bx + 1, by + 1, bw - 2, bh - 2);
        let ir = (r - 1).max(0); // track corner radius
        let fill_w = (iw as f64 * frac) as i32;
        // fill pill radius: never more than half the fill's own width
        let fill_r = if rounded { (ih / 2).min(fill_w / 2) } else { 0 };
        let cap_start = ix + iw - ir; // x where the track's right arc begins
        let nominal = ix + fill_w; // fill's flat right edge

        for dy in 0..ih {
            let t_inset = Self::row_inset(dy, ih, ir);
            let tr_x0 = ix + t_inset;
            let tr_x1 = ix + iw - t_inset;
            if tr_x0 >= tr_x1 {
                continue;
            }
            // track row
            self.fill_row(iy + dy, tr_x0, tr_x1, bg);
            if fill_w <= 0 {
                continue;
            }
            let x1 = if nominal < cap_start {
                // tip inside the flat zone: fill's own pill arc
                nominal - Self::row_inset(dy, ih, fill_r)
            } else {
                // tip inside/past the track's right cap: the mask supplies
                // the curve, fill covers up to it
                nominal.min(tr_x1)
            };
            if x1 > tr_x0 {
                self.fill_row(iy + dy, tr_x0, x1, fill);
            }
        }
    }

    /// Blend one pixel towards `c` by quarter-steps (2x2 SSAA coverage).
    fn blend_px(&mut self, x: i32, y: i32, c: Rgba, cov: u32) {
        if cov == 0 || x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as usize) * self.w + x as usize) * 4;
        let a = cov as f64 / 4.0;
        let inv = 1.0 - a;
        self.px[i] = (c.0 as f64 * a + self.px[i] as f64 * inv).round() as u8;
        self.px[i + 1] = (c.1 as f64 * a + self.px[i + 1] as f64 * inv).round() as u8;
        self.px[i + 2] = (c.2 as f64 * a + self.px[i + 2] as f64 * inv).round() as u8;
        self.px[i + 3] = 255;
    }

    /// Ring (donut) progress shape — clockwise arc from 12 o'clock with
    /// rounded caps, 2x2 supersampled so the curved edges are smooth.
    /// atan2 is only evaluated for subsamples inside the annulus
    /// (~35% of the bounding box), keeping a pair of rings at ~2ms.
    fn draw_ring(&mut self, bx: i32, by: i32, bw: i32, bh: i32, frac: f64, bg: Rgba, fill: Rgba) {
        use std::f64::consts::TAU;
        let cx = bx as f64 + bw as f64 / 2.0;
        let cy = by as f64 + bh as f64 / 2.0;
        let outer_r = bw.min(bh) as f64 / 2.0;
        if outer_r < 12.0 {
            return;
        }
        let thick = (outer_r * 0.18).clamp(5.0, outer_r * 0.45);
        let inner_r = outer_r - thick;
        let mid_r = inner_r + thick / 2.0;
        let cap_r = thick / 2.0;
        let cap_r2 = cap_r * cap_r;
        let sweep = frac.clamp(0.0, 1.0) * TAU;
        // cap blob centers ride the ring midline; start = 12 o'clock
        let (scx, scy) = (cx, cy - mid_r);
        let (ecx, ecy) = (cx + mid_r * sweep.sin(), cy - mid_r * sweep.cos());
        let (o2, i2) = (outer_r * outer_r, inner_r * inner_r);

        let x0 = bx.max(0);
        let y0 = by.max(0);
        let x1 = (bx + bw).min(self.w as i32);
        let y1 = (by + bh).min(self.h as i32);
        for py in y0..y1 {
            for px_x in x0..x1 {
                let (mut tcov, mut fcov) = (0u32, 0u32);
                for sy in 0..2 {
                    for sx in 0..2 {
                        let fx = px_x as f64 + 0.25 + 0.5 * sx as f64;
                        let fy = py as f64 + 0.25 + 0.5 * sy as f64;
                        let dx = fx - cx;
                        let dy = fy - cy;
                        let d2 = dx * dx + dy * dy;
                        if d2 >= o2 || d2 <= i2 {
                            continue;
                        }
                        tcov += 1;
                        if sweep <= 0.0 {
                            continue;
                        }
                        // angle clockwise from 12 o'clock, normalized [0,TAU)
                        let mut ang = dx.atan2(-dy);
                        if ang < 0.0 {
                            ang += TAU;
                        }
                        let in_arc = ang <= sweep;
                        let in_start = (fx - scx).powi(2) + (fy - scy).powi(2) <= cap_r2;
                        let in_end =
                            sweep < TAU && (fx - ecx).powi(2) + (fy - ecy).powi(2) <= cap_r2;
                        if in_arc || in_start || in_end {
                            fcov += 1;
                        }
                    }
                }
                self.blend_px(px_x, py, bg, tcov);
                self.blend_px(px_x, py, fill, fcov);
            }
        }
    }

    /// Ring-gauge bar widget: ring + label centered in the inner disc,
    /// shrink-to-fit so long real-value/total strings never spill over
    /// the ring itself.
    fn draw_ring_bar(&mut self, w: &crate::theme::Widget, frac: f64, s: &SysSample, now: f64) {
        let fill = w.bar_color(frac);
        self.draw_ring(
            w.x as i32,
            w.y as i32,
            w.w as i32,
            w.h as i32,
            frac,
            Rgba(w.bar_bg[0], w.bar_bg[1], w.bar_bg[2]),
            Rgba(fill[0], fill[1], fill[2]),
        );
        let txt = w.bar_text(s, now);
        if txt.is_empty() {
            return;
        }
        let outer_r = w.w.min(w.h) / 2.0;
        if outer_r < 12.0 {
            return;
        }
        let thick = (outer_r * 0.18).clamp(5.0, outer_r * 0.45);
        let inner_d = (outer_r - thick) * 2.0;
        let max_w = inner_d * 0.8;
        let cx = w.x + w.w / 2.0;
        let cy = w.y + w.h / 2.0;
        let ink = Rgba(w.color[0], w.color[1], w.color[2]);

        // real+total ("16.3 / 31.2 GB") stacks into two lines inside the
        // ring — the split leaves each line short, so both render FAR
        // bigger than the side-by-side form ever could in the same disc.
        if let Some((used, total)) = txt.split_once(" / ") {
            let max_h = inner_d * 0.66;
            let gap_ratio = 0.10;
            let sub_ratio = 0.62;
            let mut px = w.font_size.max(6.0);
            let (mut lay1, mut lay2, mut gap);
            loop {
                lay1 = self.layout(used, px, w.typeface);
                lay2 = self.layout(total, px * sub_ratio, w.typeface);
                gap = px * gap_ratio;
                let block_h = lay1.th + gap + lay2.th;
                let wide = lay1.tw.max(lay2.tw);
                if (wide <= max_w && block_h <= max_h) || px <= 7.0 {
                    break;
                }
                let ratio = (max_w / wide.max(1.0)).min(max_h / block_h.max(1.0));
                px = (px * ratio).floor().min(px - 1.0).max(6.0);
            }
            if !lay1.glyphs.is_empty() {
                let block_h = lay1.th + gap + lay2.th;
                let top = cy - block_h / 2.0;
                let y1 = top - lay1.min_y;
                let y2 = top + lay1.th + gap - lay2.min_y;
                for (lay, oy) in [(&lay1, y1), (&lay2, y2)] {
                    let ox = cx - lay.tw / 2.0 - lay.min_x;
                    if w.shadow {
                        self.draw_layout(lay, ox + 1.0, oy + 1.0, Rgba(0, 0, 0));
                    }
                    self.draw_layout(lay, ox, oy, ink);
                }
            }
            return;
        }

        let max_h = inner_d * 0.5;
        let lay = self.fitted(&txt, w, max_w, max_h);
        if !lay.glyphs.is_empty() {
            let ox = cx - lay.tw / 2.0 - lay.min_x;
            let oy = cy - lay.th / 2.0 - lay.min_y;
            if w.shadow {
                self.draw_layout(&lay, ox + 1.0, oy + 1.0, Rgba(0, 0, 0));
            }
            self.draw_layout(&lay, ox, oy, ink);
        }
    }

    /// Progress bar widget: bar + centered % text.
    fn draw_bar(&mut self, w: &crate::theme::Widget, frac: f64, s: &SysSample, now: f64) {
        if w.bar_shape == BarShape::Ring {
            return self.draw_ring_bar(w, frac, s, now);
        }
        let fill = w.bar_color(frac);
        let fill = Rgba(fill[0], fill[1], fill[2]);
        let bg = Rgba(w.bar_bg[0], w.bar_bg[1], w.bar_bg[2]);
        let (x, y, width, height) = (w.x as i32, w.y as i32, w.w as i32, w.h as i32);
        if w.bar_shape == BarShape::Segments {
            let count = (width / 11).clamp(1, 64);
            let gap = if count > 1 { 3 } else { 0 };
            let lit = (frac * count as f64).round() as i32;
            for i in 0..count {
                let start = (width + gap) * i / count;
                let end = (width + gap) * (i + 1) / count - gap;
                let color = if i < lit { fill } else { bg };
                self.fill_rounded(x + start, y, end - start, height, 0, color);
            }
        } else {
            self.draw_progress_bar(
                x,
                y,
                width,
                height,
                frac,
                Rgba(w.bar_border[0], w.bar_border[1], w.bar_border[2]),
                bg,
                fill,
                w.bar_rounded,
            );
        }
        // % / real-value text centered in the bar, capped to bar height
        let txt = w.bar_text(s, now);
        if txt.is_empty() {
            return;
        }
        let px = w.font_size.min((w.h as i32 - 8).max(6) as f32).max(6.0);
        let lay = self.layout(&txt, px, w.typeface);
        if !lay.glyphs.is_empty() {
            let ox = w.x + (w.w - lay.tw) / 2.0 - lay.min_x;
            let oy = w.y + (w.h - lay.th) / 2.0 - lay.min_y;
            if w.shadow {
                self.draw_layout(&lay, ox + 1.0, oy + 1.0, Rgba(0, 0, 0));
            }
            self.draw_layout(&lay, ox, oy, Rgba(w.color[0], w.color[1], w.color[2]));
        }
    }

    /// Usage-history sparkline: rounded panel + a line plotted over the
    /// widget's remember window (background comes from bar_bg/bar_border).
    fn draw_history_sparkline(&mut self, w: &Widget) {
        let x = w.x.round() as i32;
        let y = w.y.round() as i32;
        let bw = w.w.round() as i32;
        let bh = w.h.round() as i32;
        if bw < 12 || bh < 12 {
            return;
        }
        let r = if w.bar_rounded { (bh / 10).clamp(2, 8) } else { 0 };
        self.fill_rounded(
            x,
            y,
            bw,
            bh,
            r,
            Rgba(w.bar_border[0], w.bar_border[1], w.bar_border[2]),
        );
        self.fill_rounded(
            x + 1,
            y + 1,
            bw - 2,
            bh - 2,
            (r - 1).max(0),
            Rgba(w.bar_bg[0], w.bar_bg[1], w.bar_bg[2]),
        );
        let (ix, iy, iw, ih) = (x + 3, y + 3, bw - 6, bh - 6);
        if iw < 4 || ih < 4 {
            return;
        }
        let pts = crate::usagelog::history_series(w.history_metric, w.history_minutes);
        if pts.len() < 2 {
            let lay = self.layout("No data yet", (ih as f32 * 0.35).clamp(10.0, 28.0), w.typeface);
            if !lay.glyphs.is_empty() {
                let ox = x as f32 + (bw as f32 - lay.tw) / 2.0 - lay.min_x;
                let oy = y as f32 + (bh as f32 - lay.th) / 2.0 - lay.min_y;
                self.draw_layout(&lay, ox, oy, Rgba(w.color[0], w.color[1], w.color[2]));
            }
            return;
        }
        let now = chrono::Local::now().timestamp_millis() as f64 / 1000.0;
        let span = f64::from(w.history_minutes.max(1)) * 60.0;
        let t0 = now - span;
        let percent = matches!(
            w.history_metric,
            crate::usagelog::HistoryMetric::CpuLoad
                | crate::usagelog::HistoryMetric::GpuLoad
                | crate::usagelog::HistoryMetric::RamLoad
                | crate::usagelog::HistoryMetric::VramLoad
        );
        let (lo, hi) = if percent {
            (0.0, 100.0)
        } else {
            let (mut vmin, mut vmax) = (f64::INFINITY, f64::NEG_INFINITY);
            for (_, v) in &pts {
                vmin = vmin.min(*v);
                vmax = vmax.max(*v);
            }
            let pad = (vmax - vmin).max(1.0) * 0.08;
            (vmin - pad, vmax + pad)
        };
        let col = Rgba(w.color[0], w.color[1], w.color[2]);
        let mut prev: Option<i32> = None;
        let x0 = ix;
        let x1 = ix + iw;
        for px in x0..x1 {
            let frac = if iw > 1 {
                f64::from(px - x0) / f64::from(iw - 1)
            } else {
                1.0
            };
            let t = t0 + frac * span;
            let idx = pts.partition_point(|(ts, _)| *ts <= t);
            let val = if idx == 0 {
                None
            } else if idx >= pts.len() {
                Some(pts[pts.len() - 1].1)
            } else {
                let (t1, v1) = pts[idx];
                let (t0, v0) = pts[idx - 1];
                if t1 <= t0 {
                    Some(v1)
                } else {
                    let a = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
                    Some(v0 + (v1 - v0) * a)
                }
            };
            if let Some(v) = val {
                let fy = (v - lo) / (hi - lo);
                let yy = iy + ih - 1 - (fy.clamp(0.0, 1.0) * f64::from(ih - 1)).round() as i32;
                let (ya, yb) = match prev {
                    Some(py) => (py.min(yy), py.max(yy)),
                    None => (yy, yy),
                };
                for ly in ya..=yb {
                    self.fill_row(ly, px, px + 2, col);
                }
                prev = Some(yy);
            } else {
                prev = None;
            }
        }
    }

    /// Compose the full scene: background + every visible widget.
    /// Font size is always honored — the box auto-grows instead.
    /// Returns (id, needed_w, needed_h) for widgets whose box must grow.
    pub fn draw(
        &mut self,
        widgets: &[Widget],
        bg: &mut BgEngine,
        s: &SysSample,
        now_secs: f64,
    ) -> Vec<(u32, f32, f32)> {
        bg.blit(&mut self.px);
        self.draw_widgets(widgets, s, now_secs, None)
    }

    /// Draw only the widgets matching `want_static` into `self.px`
    /// (None = all widgets — the single-pass path).
    fn draw_calendar_panel(&mut self, w: &Widget, time: &str, date: &str) {
        let cyan = Rgba(87, 224, 247);
        let pink = Rgba(255, 155, 226);
        let white = Rgba(w.color[0], w.color[1], w.color[2]);
        let sx = w.w / 640.0;
        let sy = w.h / 289.0;
        let mut rect = |x: f32, y: f32, width: f32, height: f32, color| {
            self.fill_rounded(
                (w.x + x * sx).round() as i32, (w.y + y * sy).round() as i32,
                (width * sx).round() as i32, (height * sy).round() as i32, 0, color,
            );
        };
        rect(0., 0., 640., 289., Rgba(23, 26, 34));
        for (x, accent) in [(0., cyan), (320., pink)] {
            rect(x, 0., 320., 3., accent);
            rect(x, 286., 320., 3., accent);
        }
        for i in 0..3 {
            let dx = i as f32 * 15.;
            for row in 0..24 {
                let offset = row as f32 * 0.4;
                rect(25. + dx - offset, 207. + row as f32, 9., 1., cyan);
                rect(606. - dx + offset, 207. + row as f32, 9., 1., pink);
            }
        }
        let mut label = |s: &str, x: f32, y: f32, width: f32, height: f32, size: f32, color| {
            let mut style = w.clone();
            style.font_size = size * sx.min(sy);
            let lay = self.fitted(s, &style, width * sx, height * sy);
            let left = w.x + x * sx - lay.tw / 2. - lay.min_x;
            let top = w.y + y * sy - lay.th / 2. - lay.min_y;
            if w.shadow {
                self.draw_layout(&lay, left + 2., top + 2., Rgba(0, 0, 0));
            }
            self.draw_layout(&lay, left, top, color);
        };
        if let Some((hours, minutes)) = time.split_once(':').filter(|_| !w.clock_seconds) {
            label(hours, 178., 101., 242., 160., w.font_size, cyan);
            let (minutes, center) = if let Some((digits, period)) = minutes.split_once(' ') {
                label(period, 320., 164., 47., 23., 27., white);
                (digits, 87.)
            } else {
                (minutes, 101.)
            };
            label(":", 320., center, 40., 106., w.font_size * 0.8, white);
            label(minutes, 462., 101., 242., 160., w.font_size, pink);
        } else {
            label(time, 320., 101., 600., 160., w.font_size, white);
        }
        label(date, 320., 219., 474., 38., 42., white);
        label("CPU", 160., 265., 110., 24., 29., cyan);
        label("GPU", 480., 265., 110., 24., 29., pink);
    }

    fn draw_widgets(
        &mut self,
        widgets: &[Widget],
        s: &SysSample,
        now_secs: f64,
        want_static: Option<bool>,
    ) -> Vec<(u32, f32, f32)> {
        const PAD_X: f32 = 16.0;
        const PAD_Y: f32 = 10.0;
        let mut grows = Vec::new();
        for w in widgets {
            if !w.visible {
                continue;
            }
            if let Some(st) = want_static
                && w.is_static() != st
            {
                continue;
            }
            if !w.sensor_theme.is_empty() && self.draw_skin(w, s, now_secs) {
                continue;
            }
            // progress-bar mode: box strictly defines bar dimensions
            if w.bar {
                if let Some(frac) = w.bar_percent(s) {
                    self.draw_bar(w, frac, s, now_secs);
                }
                continue;
            }
            if matches!(w.kind, crate::theme::WidgetKind::HistorySparkline) {
                self.draw_history_sparkline(w);
                continue;
            }
            let txt = w.text(s, now_secs);
            if txt.is_empty() {
                continue;
            }
            if w.calendar_panel && matches!(w.kind, crate::theme::WidgetKind::Clock)
                && let Some((time, date)) = txt.split_once('\n')
            {
                self.draw_calendar_panel(w, time, date);
                continue;
            }
            // A transient missing/invalid file must not resize the saved box.
            let fit = w.fit_text || !w.sensor_theme.is_empty();
            let lay = if fit {
                self.fitted(&txt, w, w.w, w.h)
            } else {
                self.layout(&txt, w.font_size.max(6.0), w.typeface)
            };
            if lay.glyphs.is_empty() {
                continue;
            }
            // effective box = stored box grown to fit the text ink (never shrink)
            let (bw, bh) = if fit {
                (w.w, w.h)
            } else {
                (w.w.max(lay.tw + PAD_X), w.h.max(lay.th + PAD_Y))
            };
            if bw > w.w || bh > w.h {
                grows.push((w.id, bw, bh));
            }
            // center the ink box inside the (grown) widget box
            let ox = match w.align {
                Align::Left => w.x - lay.min_x,
                Align::Center => w.x + (bw - lay.tw) / 2.0 - lay.min_x,
                Align::Right => w.x + bw - lay.tw - lay.min_x,
            };
            let oy = w.y + (bh - lay.th) / 2.0 - lay.min_y;
            // subtle dark halo for readability over bright bgs
            if w.shadow {
                self.draw_layout(&lay, ox + 2.0, oy + 2.0, Rgba(0, 0, 0));
            }
            self.draw_layout(&lay, ox, oy, Rgba(w.color[0], w.color[1], w.color[2]));
        }
        grows
    }

    /// Layered compose for the headless loop: `base_px` holds bg + static
    /// widgets (rebuilt only when `rebuild_base`); each frame is a memcpy
    /// of base + dynamic widgets only. For animated bgs `rebuild_base` is
    /// true exactly on ticks where a new media frame lands.
    pub fn draw_layered(
        &mut self,
        widgets: &[Widget],
        bg: &mut BgEngine,
        s: &SysSample,
        now_secs: f64,
        rebuild_base: bool,
    ) -> Vec<(u32, f32, f32)> {
        let mut grows = Vec::new();
        if rebuild_base {
            // draw the static composite INTO base_px via a swap — all the
            // blit/layout helpers write to self.px
            std::mem::swap(&mut self.px, &mut self.base_px);
            bg.blit(&mut self.px);
            grows.extend(self.draw_widgets(widgets, s, now_secs, Some(true)));
            std::mem::swap(&mut self.px, &mut self.base_px);
        }
        self.px.copy_from_slice(&self.base_px);
        grows.extend(self.draw_widgets(widgets, s, now_secs, Some(false)));
        grows
    }

    /// Encode px buffer as JPEG into `out` (caller-owned, reused across
    /// frames — no per-frame alloc). Auto-drops quality under the cap.
    /// Never hand the serial engine an oversized or partially encoded frame.
    pub fn encode_jpeg(
        &self,
        quality: u8,
        buf: &[u8],
        w: usize,
        h: usize,
        out: &mut Vec<u8>,
    ) -> bool {
        let mut q = quality.clamp(1, 100);
        loop {
            out.clear();
            let mut enc = Encoder::new(&mut *out, q);
            // jpeg-encoder defaults to 4:4:4 at Q >= 90. The L24 displayed
            // a cropped checkerboard for those frames. Keep the same 2x2
            // sampling used by the working Q85 stream, even on retries.
            enc.set_sampling_factor(SamplingFactor::F_2_2);
            if enc
                .encode(buf, w as u16, h as u16, ColorType::Rgba)
                .is_err()
            {
                break;
            }
            if out.len() <= JPEG_MAX_KB * 1024 {
                return true;
            }
            if q == 1 {
                break;
            }
            q = q.saturating_sub(5).max(1);
        }
        out.clear();
        false
    }
}

/// Rotate an RGBA buffer CW into `out` (reused across frames — no
/// per-frame alloc). Returns the destination dims.
pub fn rotate_rgba_into(
    src: &[u8],
    sw: usize,
    sh: usize,
    deg: u16,
    out: &mut Vec<u8>,
) -> (usize, usize) {
    match deg {
        0 => {
            out.clear();
            out.extend_from_slice(src);
            (sw, sh)
        }
        180 => {
            out.resize(sw * sh * 4, 0);
            for y in 0..sh {
                for x in 0..sw {
                    let si = (y * sw + x) * 4;
                    let di = ((sh - 1 - y) * sw + (sw - 1 - x)) * 4;
                    out[di..di + 4].copy_from_slice(&src[si..si + 4]);
                }
            }
            (sw, sh)
        }
        90 | 270 => {
            let (dw, dh) = (sh, sw);
            out.resize(sw * sh * 4, 0);
            for y in 0..dh {
                for x in 0..dw {
                    let (sx, sy) = if deg == 90 {
                        (y, sh - 1 - x)
                    } else {
                        (sw - 1 - y, x)
                    };
                    let si = (sy * sw + sx) * 4;
                    let di = (y * dw + x) * 4;
                    out[di..di + 4].copy_from_slice(&src[si..si + 4]);
                }
            }
            (dw, dh)
        }
        _ => {
            out.clear();
            out.extend_from_slice(src);
            (sw, sh)
        }
    }
}

/// Rotate an RGBA buffer CW into the panel's native 640x480.
/// src dims must be 640x480 (rot 0/180) or 480x640 (rot 90/270).
pub fn rotate_rgba(src: &[u8], sw: usize, sh: usize, deg: u16) -> (Vec<u8>, usize, usize) {
    match deg {
        0 => (src.to_vec(), sw, sh),
        180 => {
            let mut out = vec![0u8; sw * sh * 4];
            for y in 0..sh {
                for x in 0..sw {
                    let si = (y * sw + x) * 4;
                    let di = ((sh - 1 - y) * sw + (sw - 1 - x)) * 4;
                    out[di..di + 4].copy_from_slice(&src[si..si + 4]);
                }
            }
            (out, sw, sh)
        }
        90 | 270 => {
            // dest dims = sh x sw
            let (dw, dh) = (sh, sw);
            let mut out = vec![0u8; sw * sh * 4];
            for y in 0..dh {
                for x in 0..dw {
                    let (sx, sy) = if deg == 90 {
                        // CW: dest(x,y) = src(y, sh-1-x)
                        (y, sh - 1 - x)
                    } else {
                        // CCW: dest(x,y) = src(sw-1-y, x)
                        (sw - 1 - y, x)
                    };
                    let si = (sy * sw + sx) * 4;
                    let di = (y * dw + x) * 4;
                    out[di..di + 4].copy_from_slice(&src[si..si + 4]);
                }
            }
            (out, dw, dh)
        }
        _ => (src.to_vec(), sw, sh),
    }
}
