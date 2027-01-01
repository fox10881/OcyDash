//! Editable starter. No artwork, external files or extra decoding.
use crate::theme::{
    Align, Background, BarShape, Theme, Typeface, Widget, WidgetKind as K, smart::Smart,
};

const MINT: [u8; 3] = [100, 231, 186];
const BLUE: [u8; 3] = [114, 181, 255];
const LIGHT: [u8; 3] = [234, 241, 252];
const DIM: [u8; 3] = [163, 179, 204];

pub fn starter(rotation: u16) -> Theme {
    let mut smart = Smart::new();
    smart.home = "Overview".into();
    smart.add("Combined".into(), layout(3, rotation), vec![1, 2]);
    smart.add("Graphics".into(), layout(2, rotation), vec![2]);
    smart.add("Processor".into(), layout(1, rotation), vec![1]);
    Theme {
        name: "Pulse".into(),
        rotation,
        widgets: layout(0, rotation),
        background: Background::Color {
            color: [11, 17, 29],
        },
        smart: Some(Box::new(smart)),
        next_id: 100,
        ..Theme::default()
    }
}

fn layout(mode: usize, rotation: u16) -> Vec<Widget> {
    let mut items = Vec::new();
    let (sx, sy) = if rotation == 90 || rotation == 270 {
        (0.75, 640.0 / 480.0)
    } else {
        (1.0, 1.0)
    };
    let mut add =
        |kind: K, x: f32, y: f32, w: f32, h: f32, size: f32, color: [u8; 3], align: Align| {
            let mut item = Widget::new(items.len() as u32 + 1, kind);
            item.x = x * sx;
            item.y = y * sy;
            item.w = w * sx;
            item.h = h * sy;
            item.font_size = size;
            item.shadow = false;
            item.fit_text = true;
            item.decimals = 0;
            item.align = align;
            item.typeface = Typeface::Bold;
            item.color = color;
            item.clock_seconds = false;
            if item.supports_bar() {
                item.bar = true;
                item.bar_shape = if h > 60.0 {
                    BarShape::Ring
                } else {
                    BarShape::Linear
                };
                item.bar_label = h > 60.0;
                item.bar_bg = [32, 44, 62];
                item.bar_border = item.bar_bg;
                item.bar_fill = [color; 4];
                item.color = LIGHT;
            }
            items.push(item);
        };
    use Align::*;
    let label = |s: &str| K::CustomText { text: s.into() };
    let title = [
        "SYSTEM   /   OVERVIEW",
        "CPU   /   PROCESSOR",
        "GPU   /   GRAPHICS",
        "CPU + GPU   /   LOAD",
    ][mode];
    add(
        label(title),
        22.,
        10.,
        422.,
        47.,
        24.,
        if mode == 2 { BLUE } else { MINT },
        Left,
    );
    add(K::Clock, 440., 8., 176., 52., 34., LIGHT, Right);
    if mode == 0 || mode == 3 {
        for (x, name, color, load, temp, power) in [
            (32., "CPU", MINT, K::CpuLoad, K::CpuTemp, K::CpuPower),
            (352., "GPU", BLUE, K::GpuLoad, K::GpuTemp, K::GpuPower),
        ] {
            add(label(name), x, 60., 256., 42., 25., color, Center);
            add(load, x + 30., 108., 196., 196., 47., color, Center);
            if mode == 0 {
                add(temp, x, 307., 256., 61., 42., LIGHT, Center);
            } else {
                add(temp, x - 8., 309., 140., 53., 30., LIGHT, Center);
                add(power, x + 133., 309., 130., 53., 27., DIM, Center);
            }
        }
    } else {
        let cpu = mode == 1;
        let accent = if cpu { MINT } else { BLUE };
        add(
            if cpu { K::CpuLoad } else { K::GpuLoad },
            26.,
            85.,
            264.,
            264.,
            62.,
            accent,
            Center,
        );
        let metrics = if cpu {
            [K::CpuTemp, K::CpuPower, K::CpuClock, K::CpuFan]
        } else {
            [K::GpuTemp, K::GpuPower, K::GpuCoreClock, K::GpuFan]
        };
        for (index, (name, kind)) in ["TEMP", "POWER", "CLOCK", "FAN"]
            .into_iter()
            .zip(metrics)
            .enumerate()
        {
            let y = 74. + index as f32 * 72.;
            add(label(name), 308., y, 103., 58., 20., DIM, Left);
            add(kind, 405., y, 212., 58., 34., LIGHT, Right);
        }
    }
    for (x, name, load, used, color) in [
        (24., "RAM", K::RamLoad, K::RamUsed, MINT),
        (344., "VRAM", K::GpuVramLoad, K::GpuVramUsed, BLUE),
    ] {
        add(label(name), x, 381., 107., 42., 20., DIM, Left);
        add(used, x + 105., 381., 166., 42., 24., LIGHT, Right);
        add(load, x + 6., 432., 260., 14., 12., color, Center);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{background::BgEngine, render::Renderer, sensors::SysSample};

    #[test]
    fn every_layout_matches_layered_output_and_fits_panel() {
        let sample = SysSample {
            alive: true,
            cpu_load: 100.,
            gpu_load: 100.,
            cpu_tctl: 83.,
            gpu_temp: 68.,
            cpu_power: 125.,
            gpu_power: 330.,
            cpu_clock: 5300.,
            gpu_core_clock: 2880.,
            cpu_fan: 1500.,
            gpu_fan: 2800.,
            ram_used: 31.8,
            vram_used: 15.5,
            ..Default::default()
        };
        for rotation in [0, 90] {
            let t = starter(rotation);
            let (w, h) = t.canvas_size();
            let mut r = Renderer::new(w, h);
            let mut bg = BgEngine::new(w, h);
            bg.set(&t.background);
            let mut previous = Vec::new();
            for page in [0, 1, 2, 3, 0] {
                let widgets = t.layout(page);
                assert!(widgets.iter().all(|item| item.x >= 0.
                    && item.y >= 0.
                    && item.x + item.w <= w as f32
                    && item.y + item.h <= h as f32));
                assert!(r.draw(widgets, &mut bg, &sample, 45123.).is_empty());
                let preview = r.px.clone();
                assert!(previous != preview);
                r.draw_layered(widgets, &mut bg, &sample, 45123., true);
                assert!(preview == r.px);
                let mut jpeg = Vec::new();
                assert!(r.encode_jpeg(t.jpeg_quality, &r.px, w, h, &mut jpeg));
                assert!(jpeg.len() <= crate::protocol::JPEG_MAX_KB * 1024);
                previous = preview;
            }
        }
    }

    #[test]
    fn home_export_and_pin_are_independent() {
        let mut t = starter(0);
        let gpu = t.layout(2).len();
        let home = t.widgets.len();
        t.make_home(2);
        assert_eq!((t.widgets.len(), t.layout(2).len()), (gpu, home));
        let mut single = t.page_copy(2, "Export".into());
        assert!(single.smart.is_none());
        single.widgets.clear();
        assert_eq!(t.layout(2).len(), home);
        let preview = String::from_utf8(t.preview_json(Some(2)).unwrap()).unwrap();
        let draft = Theme::parse(&preview, true).unwrap();
        assert_eq!(draft.preview_page, Some(2));
        assert_eq!(Theme::parse(&preview, false).unwrap().preview_page, None);
        assert!(
            !serde_json::to_string(&draft)
                .unwrap()
                .contains("preview_page")
        );
    }
}
