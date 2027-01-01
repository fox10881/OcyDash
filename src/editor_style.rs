//! Shared styling for the editor and gallery. No resources are loaded by the tray.
use eframe::egui::{self, Color32, FontFamily, FontId, Frame, RichText, Stroke, Ui, vec2};
use std::sync::Arc;

pub const CANVAS: Color32 = Color32::from_rgb(15, 17, 22);
pub const PANEL: Color32 = Color32::from_rgb(25, 28, 35);
pub const TOOLBAR: Color32 = Color32::from_rgb(30, 33, 41);
pub const FIELD: Color32 = Color32::from_rgb(39, 43, 53);
pub const LINE: Color32 = Color32::from_rgb(52, 57, 69);
pub const MUTED: Color32 = Color32::from_rgb(163, 173, 191);
pub const TEXT: Color32 = Color32::from_rgb(232, 236, 244);
pub const ACCENT: Color32 = Color32::from_rgb(99, 226, 175);
pub const SELECTED: Color32 = Color32::from_rgb(33, 65, 59);
pub const WARNING: Color32 = Color32::from_rgb(255, 191, 97);
pub const DANGER: Color32 = Color32::from_rgb(255, 134, 141);
pub const TRASH: &str = "\u{e74d}";
pub const FOLDER: &str = "\u{e838}";

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let family = FontFamily::Proportional;
    // Use local Windows UI fonts, retaining egui's fallback glyph coverage.
    for (name, file) in [("ui", "segoeui.ttf"), ("symbols", "segmdl2.ttf")] {
        if let Ok(bytes) = std::fs::read(crate::deps::windir("Fonts").join(file)) {
            fonts
                .font_data
                .insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            let list = fonts.families.get_mut(&family).unwrap();
            if name == "ui" {
                list.insert(0, name.into());
            } else {
                list.insert(1.min(list.len()), name.into());
            }
        }
    }
    let mut heading = family.clone();
    if let Ok(bytes) = std::fs::read(crate::deps::windir("Fonts").join("seguisb.ttf")) {
        heading = FontFamily::Name("semibold".into());
        fonts.font_data.insert(
            "semibold".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        let mut list = fonts.families[&family].clone();
        list.insert(0, "semibold".into());
        fonts.families.insert(heading.clone(), list);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Heading, FontId::new(16.0, heading));
        s.text_styles.insert(Body, FontId::proportional(14.0));
        s.text_styles.insert(Button, FontId::proportional(14.0));
        s.text_styles.insert(Small, FontId::proportional(12.5));
        s.spacing.item_spacing = vec2(8.0, 7.0);
        s.spacing.interact_size = vec2(40.0, 28.0);
        s.spacing.button_padding = vec2(10.0, 4.0);
        s.spacing.slider_width = 98.0;
        s.spacing.combo_width = 105.0;
        s.spacing.window_margin = egui::Margin::same(14);
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = TOOLBAR;
        v.window_stroke = Stroke::new(1.0, LINE);
        v.window_corner_radius = 12.into();
        v.window_highlight_topmost = false;
        v.extreme_bg_color = CANVAS;
        v.faint_bg_color = TOOLBAR;
        v.weak_text_color = Some(MUTED);
        v.selection.bg_fill = SELECTED;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.warn_fg_color = WARNING;
        v.error_fg_color = DANGER;
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        let w = &mut v.widgets;
        for (state, fill, border, fg) in [
            (&mut w.noninteractive, PANEL, LINE, TEXT),
            (&mut w.inactive, FIELD, LINE, TEXT),
            (&mut w.hovered, LINE, MUTED, Color32::WHITE),
            (&mut w.active, SELECTED, ACCENT, ACCENT),
            (&mut w.open, SELECTED, ACCENT, ACCENT),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, border);
            state.fg_stroke = Stroke::new(1.5, fg);
            state.corner_radius = 6.into();
            state.expansion = 0.0;
        }
    });
}

pub fn panel(color: Color32, x: i8, y: i8) -> Frame {
    Frame::new()
        .fill(color)
        .inner_margin(egui::Margin::symmetric(x, y))
}

pub fn dialog(id: &str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(id))
        .backdrop_color(Color32::from_black_alpha(155))
        .frame(panel(PANEL, 20, 18).corner_radius(14).stroke((1.0, LINE)))
}

pub fn title(ui: &mut Ui, icon: &str, label: impl Into<String>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(16.0).color(ACCENT));
        ui.heading(label.into());
    });
}

pub fn section(ui: &mut Ui, label: impl Into<String>) {
    ui.add_space(3.0);
    ui.separator();
    ui.label(RichText::new(label.into()).heading().size(14.0));
}

pub fn primary(label: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.into()).heading().size(14.0).color(CANVAS))
        .min_size(vec2(88.0, 34.0))
        .fill(ACCENT)
        .stroke(Stroke::NONE)
}

pub fn tool(icon: &'static str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(icon).size(15.0))
        .frame(false)
        .min_size(vec2(30.0, 32.0))
}

pub fn option(ui: &mut Ui, active: bool, label: &str, width: f32) -> bool {
    let text = RichText::new(label).color(if active { ACCENT } else { TEXT });
    ui.add(egui::Button::selectable(active, text).min_size(vec2(width, 28.0)))
        .clicked()
}

pub fn swatch(ui: &mut Ui, rgb: &mut [u8; 3]) -> bool {
    let changed = ui.color_edit_button_srgb(rgb).changed();
    ui.label(
        RichText::new(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]))
            .monospace()
            .color(MUTED),
    );
    changed
}
