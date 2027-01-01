//! egui application — canvas preview, widget editor, theme manager.
//! A render tick composites the scene and pushes JPEGs to the engine.

use crate::background::BgEngine;
use crate::display::EngineHandle;
use crate::gallery::{Gallery, GalleryAction, Source};
use crate::render::{Renderer, rotate_rgba};
use crate::sensors::{SensorHandle, SysSample};
use crate::theme::Typeface;
use crate::theme::{
    Align, Background, BarShape, Theme, Widget, WidgetKind, list_themes, themes_dir,
};
use chrono::Timelike;
#[path = "smart_editor.rs"]
mod smart_editor;

/// What the user was trying to do when the unsaved-changes dialog
/// interrupted them — executed on Save/Don't-save, dropped on Cancel.
enum PendingAction {
    Switch(PathBuf),
    New,
    SmartStarter,
    OpenGallery,
    GalleryPicked(Source),
    Close,
}
use eframe::egui::{self, Color32, ColorImage, RichText, TextureHandle, TextureOptions, Vec2};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const IMG_FILT: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp"];
const VID_FILT: &[&str] = &["mp4", "mkv", "webm", "mov", "avi"];

use crate::editor_style::*;

/// Hit zone on a widget box: interior = move, edges/corners = 8-way resize.
#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Interior,
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

impl Zone {
    fn cursor(self) -> egui::CursorIcon {
        use egui::CursorIcon::*;
        match self {
            Zone::Interior => Move,
            Zone::N | Zone::S => ResizeVertical,
            Zone::E | Zone::W => ResizeHorizontal,
            Zone::NE | Zone::SW => ResizeNeSw,
            Zone::NW | Zone::SE => ResizeNwSe,
        }
    }
}

/// Which edge/corner zone (or interior) of `w` contains canvas point (cx,cy)?
/// `hz` = edge grab thickness in canvas px.
fn zone_of(w: &crate::theme::Widget, cx: f32, cy: f32, hz: f32) -> Option<Zone> {
    if cx < w.x - hz || cx > w.x + w.w + hz || cy < w.y - hz || cy > w.y + w.h + hz {
        return None;
    }
    let l = cx < w.x + hz;
    let r = cx > w.x + w.w - hz;
    let t = cy < w.y + hz;
    let b = cy > w.y + w.h - hz;
    Some(match (t, b, l, r) {
        (true, false, true, false) => Zone::NW,
        (true, false, false, true) => Zone::NE,
        (false, true, true, false) => Zone::SW,
        (false, true, false, true) => Zone::SE,
        (true, false, _, _) => Zone::N,
        (false, true, _, _) => Zone::S,
        (_, _, true, false) => Zone::W,
        (_, _, false, true) => Zone::E,
        _ => Zone::Interior,
    })
}

pub struct EditorApp {
    feed: SensorHandle,
    /// None in editor mode — the headless service owns COM3
    engine: Option<EngineHandle>,
    stop: Arc<AtomicBool>,

    theme: Theme,
    pages: smart_editor::PageEditor,
    bg: BgEngine,
    renderer: Renderer,

    preview: Option<TextureHandle>,
    gallery: Option<Gallery>,

    selected: Option<u32>,
    theme_files: Vec<PathBuf>,
    theme_pick: String,
    drag_mode: Option<(u32, Zone)>,

    sample: SysSample,
    last_gen: u64,
    last_second: u32,
    dots: TextureHandle,
    theme_dir: PathBuf,
    dirty_render: bool,
    dirty_save: bool,
    last_frame_at: Instant,
    status: String,
    /// Cached logon task state (read once, never polled per frame).
    autorun: bool,
    /// undo history: serialized pre-edit theme snapshots, one per edit
    /// burst (continuous dragging/sliding = one burst). Capped at 64.
    undo_stack: Vec<String>,
    /// theme JSON captured at frame start — the restore point if this
    /// frame opens a new edit burst
    pre_frame_json: Option<String>,
    /// last time mark_dirty ran — gaps > 700ms separate undoable bursts
    last_mutation: Instant,
    /// interrupted action waiting on the unsaved-changes dialog
    pending: Option<PendingAction>,
    /// last time the live-preview channel `_editing.json` was rewritten —
    /// the headless trusts it only while fresh, so dirty editing
    /// heartbeats it every couple of seconds
    last_preview: Instant,
    /// theme file waiting on the delete confirmation dialog
    confirm_delete: Option<PathBuf>,
}

impl EditorApp {
    pub fn new(
        cc: &eframe::CreationContext,
        feed: SensorHandle,
        engine: Option<EngineHandle>,
        stop: Arc<AtomicBool>,
    ) -> Self {
        install(&cc.egui_ctx);
        // One small repeating tile, independent of the preview and the LCD.
        let mut tile = ColorImage::filled([20, 20], CANVAS);
        for y in 9..=10 {
            for x in 9..=10 {
                tile[(x, y)] = Color32::from_rgb(36, 40, 49);
            }
        }
        let dots = cc
            .egui_ctx
            .load_texture("workspace", tile, TextureOptions::LINEAR_REPEAT);
        // a preview file outliving its editor means a crash — the headless
        // already ignores it via freshness, but don't let it linger
        let _ = std::fs::remove_file(themes_dir().join("_editing.json"));
        // restore last-used theme if present
        let files = list_themes();
        let (theme, theme_pick) = last_saved_theme();
        let (cw, ch) = theme.canvas_size();
        let mut bg = BgEngine::new(cw, ch);
        bg.set(&theme.background);
        Self {
            sample: SysSample::default(),
            feed,
            engine,
            dots,
            theme_dir: themes_dir(),
            last_second: 0,
            theme_pick,
            stop,
            theme,
            pages: Default::default(),
            bg,
            renderer: Renderer::new(cw, ch),
            preview: None,
            gallery: None,
            selected: None,
            theme_files: files,
            drag_mode: None,
            last_gen: u64::MAX,
            dirty_render: true,
            dirty_save: false,
            last_frame_at: Instant::now() - Duration::from_secs(10),
            status: String::new(),
            autorun: crate::startup::is_enabled(),
            undo_stack: Vec::new(),
            pre_frame_json: None,
            last_mutation: Instant::now() - Duration::from_secs(60),
            pending: None,
            last_preview: Instant::now() - Duration::from_secs(60),
            confirm_delete: None,
        }
    }

    fn now_secs(&self) -> f64 {
        let t = chrono::Local::now();
        t.num_seconds_from_midnight() as f64 + f64::from(t.timestamp_subsec_millis()) / 1000.0
    }

    fn apply_rotation(&mut self, deg: u16) {
        if self.theme.rotation == deg {
            return;
        }
        self.theme.rotation = deg;
        let (cw, ch) = self.theme.canvas_size();
        self.renderer.resize(cw, ch);
        self.bg = BgEngine::new(cw, ch);
        self.bg.set(&self.theme.background);
        self.mark_dirty();
    }

    fn set_background(&mut self, bg: Background) {
        self.theme.background = bg.clone();
        self.bg.set(&bg);
        if let Some(e) = &self.bg.err {
            self.status = e.clone();
        }
        self.mark_dirty();
    }

    fn mark_dirty(&mut self) {
        // burst-aware undo snapshot: a continuous interaction (dragging a
        // widget, sliding a slider) fires mark_dirty every frame — those
        // frames are ONE undoable action. Only a mutation arriving after
        // 700ms of quiet opens a new burst, capturing the frame-start
        // state (pre_frame_json, refreshed in logic() before any ui code).
        if self.last_mutation.elapsed() > Duration::from_millis(700)
            && let Some(j) = self.pre_frame_json.take()
            && self.undo_stack.last() != Some(&j)
        {
            self.undo_stack.push(j);
            // Large smart documents must not multiply their full size by 64.
            while self.undo_stack.len() > 64
                || (self.theme.smart.is_some()
                    && self.undo_stack.len() > 1
                    && self.undo_stack.iter().map(String::len).sum::<usize>() > 4 * 1024 * 1024)
            {
                self.undo_stack.remove(0);
            }
        }
        self.last_mutation = Instant::now();
        self.pre_frame_json = None;
        self.dirty_render = true;
        self.dirty_save = true;
    }

    /// Restore the most recent pre-edit snapshot. Deliberately bypasses
    /// mark_dirty (the undo is not itself an undoable edit burst).
    fn undo(&mut self) {
        let Some(j) = self.undo_stack.pop() else {
            self.status = "Nothing to undo".into();
            return;
        };
        match serde_json::from_str::<Theme>(&j) {
            Ok(t) => {
                self.theme = t;
                self.pre_frame_json = None;
                self.last_mutation = Instant::now() - Duration::from_secs(1);
                self.pages.restore(&self.theme);
                let (cw, ch) = self.theme.canvas_size();
                self.renderer.resize(cw, ch);
                self.bg = BgEngine::new(cw, ch);
                self.bg.set(&self.theme.background);
                self.selected = None;
                self.drag_mode = None;
                self.dirty_render = true;
                self.dirty_save = true;
                self.status = "Undone".into();
            }
            Err(e) => {
                self.status = format!("Undo snapshot unreadable: {e}");
            }
        }
    }

    /// The ONLY path that commits the theme to disk. Explicit-save model:
    /// editing never touches the file — the live LCD preview flows through
    /// `_editing.json` instead — so a mistake is never permanent unless
    /// the user deliberately saves it.
    fn save_now(&mut self) {
        if self.theme.smart.is_some() {
            let stem = crate::theme::sanitize(&self.theme.name);
            if !stem.eq_ignore_ascii_case(&self.theme_pick)
                && self.theme_dir.join(format!("{stem}.json")).exists()
            {
                self.status = "Save failed: choose a new name to protect the existing theme".into();
                return;
            }
        }
        self.pre_frame_json = None;
        match self.theme.save() {
            Ok(path) => {
                self.status = format!("Saved {}", self.theme.name);
                self.theme_pick = file_stem(&path);
                crate::theme::write_last_theme(&self.theme.name);
                self.dirty_save = false;
                self.pages.pin = false;
                self.theme_files = list_themes();
                // saved file now matches the editor — preview redundant
                self.discard_preview();
            }
            Err(e) => {
                self.status = format!("Save failed: {e}");
            }
        }
    }

    /// Drop the live-preview channel — used when edits are discarded or
    /// the editor exits. The theme file itself was never touched.
    fn discard_preview(&mut self) {
        let _ = std::fs::remove_file(self.theme_dir.join("_editing.json"));
    }

    fn new_theme(&mut self) {
        let theme = Theme {
            name: format!("{} copy", self.theme.name),
            ..Theme::default()
        };
        self.replace_theme(theme, String::new());
        self.mark_dirty();
    }

    fn replace_theme(&mut self, theme: Theme, stem: String) {
        if self.pages.pin {
            self.discard_preview();
        }
        self.pages = Default::default();
        self.theme = theme;
        self.theme_pick = stem;
        let (cw, ch) = self.theme.canvas_size();
        self.renderer.resize(cw, ch);
        self.bg = BgEngine::new(cw, ch);
        self.bg.set(&self.theme.background);
        self.selected = None;
        self.drag_mode = None;
        self.undo_stack.clear();
        self.last_mutation = Instant::now() - Duration::from_secs(60);
        // The previous frame's undo snapshot belongs to a different file.
        self.pre_frame_json = None;
        self.dirty_render = true;
        self.dirty_save = false;
        self.status.clear();
    }

    fn open_gallery(&mut self) {
        self.theme_files = list_themes();
        self.gallery = Some(Gallery::new(
            &self.theme_files,
            self.sample.clone(),
            self.now_secs(),
        ));
    }

    fn open_theme_folder(&self) {
        let _ = std::process::Command::new(crate::deps::windir("explorer.exe"))
            .arg(&self.theme_dir)
            .spawn();
    }

    fn apply_gallery(&mut self, source: Source) {
        match source {
            Source::Saved(path) => self.load_theme(&path),
            Source::Original(preset) => match preset.create(&themes_dir(), self.theme.rotation) {
                Ok(path) => {
                    self.theme_files = list_themes();
                    self.load_theme(&path);
                }
                Err(e) => self.status = format!("Could not create theme: {e}"),
            },
        }
    }

    /// Continue whatever action the unsaved-changes dialog interrupted.
    fn take_pending(&mut self, ctx: &egui::Context) {
        match self.pending.take() {
            Some(PendingAction::Switch(p)) => self.load_theme(&p),
            Some(PendingAction::New) => self.new_theme(),
            Some(PendingAction::SmartStarter) => self.smart_starter(),
            Some(PendingAction::OpenGallery) => self.open_gallery(),
            Some(PendingAction::GalleryPicked(src)) => self.apply_gallery(src),
            Some(PendingAction::Close) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    /// Modal delete confirmation — permanent, removes the theme JSON and
    /// its localized media. Never offered for the open theme or originals.
    fn delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.confirm_delete else {
            return;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let response = dialog("delete_theme").show(ctx, |ui| {
            ui.set_width(350.0);
            ui.heading("Delete theme?");
            ui.label(format!(
                "“{name}” and its background media will be permanently removed."
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Delete theme").color(CANVAS)).fill(DANGER),
                    )
                    .clicked()
                {
                    return Some(true);
                }
                ui.button("Cancel").clicked().then_some(false)
            })
            .inner
        });
        if response.inner == Some(true) {
            let n = crate::theme::delete_theme_files(path);
            self.status = format!("Deleted {name} ({n} file{})", if n == 1 { "" } else { "s" });
            self.confirm_delete = None;
            if self.gallery.is_some() {
                self.open_gallery();
            } else {
                self.theme_files = list_themes();
            }
        } else if response.inner == Some(false) || response.should_close() {
            self.confirm_delete = None;
        }
    }

    fn unsaved_dialog(&mut self, ctx: &egui::Context) {
        if self.pending.is_none() {
            return;
        }
        let response = dialog("unsaved").show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading("Save changes?");
            ui.label(format!(
                "You have unsaved changes to “{}”.",
                self.theme.name
            ));
            if self.status.starts_with("Save failed") {
                ui.colored_label(DANGER, &self.status);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(primary("Save")).clicked() {
                    return Some(true);
                }
                if ui.button("Don't save").clicked() {
                    return Some(false);
                }
                if ui.button("Cancel").clicked() {
                    self.pending = None;
                }
                None
            })
            .inner
        });
        match response.inner {
            Some(true) => {
                self.save_now();
                if !self.dirty_save {
                    self.take_pending(ctx);
                }
            }
            Some(false) => {
                self.discard_preview();
                self.dirty_save = false;
                // Dismissing the gallery without opening a tile must not
                // bring a discarded draft back into the editor.
                if matches!(self.pending, Some(PendingAction::OpenGallery)) {
                    let (theme, stem) = last_saved_theme();
                    self.replace_theme(theme, stem);
                }
                self.take_pending(ctx);
            }
            None if response.should_close() => self.pending = None,
            None => {}
        }
    }

    fn load_theme(&mut self, path: &PathBuf) {
        if let Some(t) = Theme::load(path) {
            self.replace_theme(t, file_stem(path));
            crate::theme::write_last_theme(&self.theme.name);
            self.status = format!("Loaded {}", self.theme.name);
        } else {
            self.status = format!("Could not load {}", path.display());
        }
    }

    /// one render tick → preview texture + device frame
    fn render_tick(&mut self, ctx: &egui::Context, now: f64) {
        let grows = self.renderer.draw(
            self.theme.layout(self.pages.edit),
            &mut self.bg,
            &self.sample,
            now,
        );
        // persist auto-grown boxes (box always wraps its text)
        if !grows.is_empty() {
            self.pre_frame_json = None;
            for (id, bw, bh) in grows {
                if let Some(w) = self
                    .theme
                    .layout_mut(self.pages.edit)
                    .iter_mut()
                    .find(|x| x.id == id)
                {
                    if bw > w.w {
                        w.w = bw;
                    }
                    if bh > w.h {
                        w.h = bh;
                    }
                }
            }
            self.dirty_save = true;
        }

        // Preview is ALWAYS the un-rotated user-space frame — rotation is
        // applied only to the bytes that go to the device.
        let img = ColorImage::from_rgba_unmultiplied(
            [self.renderer.w, self.renderer.h],
            &self.renderer.px,
        );
        match &mut self.preview {
            Some(t) => t.set(img, TextureOptions::LINEAR),
            None => self.preview = Some(ctx.load_texture("preview", img, TextureOptions::LINEAR)),
        }

        // A standalone editor only needs the preview texture.
        self.last_frame_at = Instant::now();
        let Some(eng) = &self.engine else { return };
        let (rgba, w, h) = rotate_rgba(
            &self.renderer.px,
            self.renderer.w,
            self.renderer.h,
            self.theme.rotation,
        );
        let mut jpeg = Vec::new();
        if self
            .renderer
            .encode_jpeg(self.theme.jpeg_quality, &rgba, w, h, &mut jpeg)
        {
            eng.push_frame(jpeg);
        }
    }

    // ---------- UI pieces ----------

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top")
            .frame(panel(TOOLBAR, 16, 12))
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    let compact = ui.available_width() < 975.0;
                    let (mark, _) = ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::hover());
                    ui.painter()
                        .circle_stroke(mark.center(), 10.5, (5.0, ACCENT));
                    ui.label(RichText::new("OcyDash").heading().size(21.0));
                    ui.add_space(if compact { 2.0 } else { 14.0 });
                    ui.separator();

                    if !compact {
                        ui.label(RichText::new("Theme").color(MUTED));
                    }
                    let name = egui::TextEdit::singleline(&mut self.theme.name)
                        .hint_text("Theme name")
                        .margin(egui::Margin::symmetric(9, 6))
                        .desired_width(if compact { 114.0 } else { 168.0 });
                    if ui.add(name).on_hover_text("Edit theme name").changed() {
                        self.mark_dirty();
                    }
                    let star = if self.dirty_save { "*" } else { " " };
                    ui.label(RichText::new(star).heading().size(20.0).color(WARNING))
                        .on_hover_text("Unsaved changes • Save with Ctrl+S");
                    egui::ComboBox::from_id_salt("theme_pick")
                        .selected_text("Open theme")
                        .width(122.0)
                        .show_ui(ui, |ui| {
                            if self.theme_files.is_empty() {
                                ui.weak("No saved themes");
                            }
                            let mut picked = None;
                            for p in &self.theme_files {
                                let n = p.file_stem().unwrap_or_default().to_string_lossy();
                                if ui
                                    .selectable_label(self.theme_pick == n, n.as_ref())
                                    .clicked()
                                {
                                    picked = Some(p.clone());
                                }
                            }
                            if let Some(pp) = picked {
                                if self.dirty_save {
                                    self.pending = Some(PendingAction::Switch(pp));
                                } else {
                                    self.load_theme(&pp);
                                }
                            }
                        });
                    if ui
                        .add(tool("\u{e72c}"))
                        .on_hover_text("Rescan theme folder")
                        .clicked()
                    {
                        self.theme_files = list_themes();
                    }
                    if ui
                        .add(tool(FOLDER))
                        .on_hover_text("Open themes folder")
                        .clicked()
                    {
                        self.open_theme_folder();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(primary("\u{e74e}   Save"))
                            .on_hover_text("Save theme (Ctrl+S)")
                            .clicked()
                        {
                            self.save_now();
                        }
                        if ui
                            .add_enabled(!self.undo_stack.is_empty(), tool("\u{e7a7}"))
                            .on_hover_text(format!(
                                "Undo (Ctrl+Z) • {} available",
                                self.undo_stack.len()
                            ))
                            .clicked()
                        {
                            self.undo();
                        }
                        ui.separator();
                        if ui
                            .add(
                                egui::Button::new("\u{e710}   New")
                                    .min_size(egui::vec2(74.0, 34.0)),
                            )
                            .clicked()
                        {
                            if self.dirty_save {
                                self.pending = Some(PendingAction::New);
                            } else {
                                self.new_theme();
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new("\u{e8a9}   Gallery")
                                    .min_size(egui::vec2(94.0, 34.0)),
                            )
                            .on_hover_text("Browse saved themes and originals")
                            .clicked()
                        {
                            if self.dirty_save {
                                self.pending = Some(PendingAction::OpenGallery);
                            } else {
                                self.open_gallery();
                            }
                        }
                    });
                });
            });
    }

    fn gallery(&mut self, ctx: &egui::Context) {
        let Some(gallery) = &mut self.gallery else {
            return;
        };
        let picked = gallery.show(ctx, &self.theme_pick);
        // picking a theme closes the gallery; deleting tiles keeps it
        // open — the user is usually cleaning up several at once
        if !gallery.open || matches!(picked, Some(GalleryAction::Open(_))) {
            self.gallery = None;
        }
        match picked {
            Some(GalleryAction::Open(source)) => {
                if self.dirty_save {
                    self.pending = Some(PendingAction::GalleryPicked(source));
                } else {
                    self.apply_gallery(source);
                }
            }
            Some(GalleryAction::Delete(path)) => {
                self.confirm_delete = Some(path);
            }
            None => {}
        }
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("left")
            .frame(panel(PANEL, 14, 12))
            .exact_size(250.0)
            .resizable(false)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("layers")
                    .show(ui, |ui| {
                        title(ui, "\u{e91b}", "Background");
                        let bg = &self.theme.background;
                        let solid = matches!(bg, Background::Color { .. });
                        let image = matches!(bg, Background::Image { .. });
                        let video = matches!(bg, Background::Video { .. });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if option(ui, solid, "Color", 58.0) && !solid {
                                self.set_background(Background::Color { color: [8, 10, 16] });
                            }
                            if option(ui, image, "Image / GIF", 90.0)
                                && let Some(path) = pick_media("image", IMG_FILT)
                            {
                                self.set_background(Background::Image { path });
                            }
                            if option(ui, video, "Video", 59.0)
                                && let Some(path) = pick_media("video", VID_FILT)
                            {
                                self.set_background(Background::Video { path, fps: 15 });
                            }
                        });

                        let mut pending = None;
                        let mut fps_changed = false;
                        match &mut self.theme.background {
                            Background::Color { color } => {
                                let mut rgb = *color;
                                if ui.horizontal(|ui| swatch(ui, &mut rgb)).inner {
                                    pending = Some(Background::Color { color: rgb });
                                }
                            }
                            Background::Image { path } => {
                                if media_row(ui, path)
                                    && let Some(path) = pick_media("image", IMG_FILT)
                                {
                                    pending = Some(Background::Image { path });
                                }
                            }
                            Background::Video { path, fps } => {
                                let file = media_row(ui, path)
                                    .then(|| pick_media("video", VID_FILT))
                                    .flatten();
                                let r = ui.add(egui::Slider::new(fps, 1..=30).text("FPS"));
                                fps_changed = r.changed();
                                // Keep one decoder while dragging, then commit the new rate.
                                if file.is_some()
                                    || r.drag_stopped()
                                    || (fps_changed && !r.dragged())
                                {
                                    pending = Some(Background::Video {
                                        path: file.unwrap_or_else(|| path.clone()),
                                        fps: *fps,
                                    });
                                }
                            }
                        }
                        if let Some(bg) = pending {
                            self.set_background(bg);
                        } else if fps_changed {
                            self.mark_dirty();
                        }
                        if let Some(e) = &self.bg.err {
                            ui.colored_label(WARNING, e);
                        }

                        ui.add_space(5.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            title(ui, "\u{e81e}", "Widgets");
                            ui.weak(self.theme.layout(self.pages.edit).len().to_string());
                        });
                        egui::ComboBox::from_id_salt("add_widget")
                            .width(216.0)
                            .height(360.0)
                            .selected_text(RichText::new("\u{e710}    Add widget").color(ACCENT))
                            .show_ui(ui, |ui| {
                                for (label, kind) in WidgetKind::ALL {
                                    if ui.selectable_label(false, *label).clicked() {
                                        let id = self.theme.alloc_id();
                                        let mut w = Widget::new(id, kind.clone());
                                        let (cw, ch) = self.theme.canvas_size();
                                        w.x = (cw as f32 - w.w) / 2.0;
                                        w.y = (ch as f32 - w.h) / 2.0;
                                        self.theme.layout_mut(self.pages.edit).push(w);
                                        self.selected = Some(id);
                                        self.mark_dirty();
                                    }
                                }
                            });
                        ui.spacing_mut().item_spacing = egui::vec2(2.0, 3.0);
                        if self.theme.layout(self.pages.edit).is_empty() {
                            ui.add_space(8.0);
                            ui.weak("Add a widget to start editing.");
                        }
                        let mut to_delete = None;
                        for w in self.theme.layout(self.pages.edit) {
                            ui.push_id(w.id, |ui| {
                                ui.horizontal(|ui| {
                                    let selected = self.selected == Some(w.id);
                                    if widget_row(ui, w, selected) {
                                        self.selected = (!selected).then_some(w.id);
                                    }
                                    if ui.add(tool(TRASH)).on_hover_text("Delete widget").clicked()
                                    {
                                        to_delete = Some(w.id);
                                    }
                                });
                            });
                        }
                        if let Some(id) = to_delete {
                            self.delete_widget(id);
                        }
                    });
            });
    }

    fn delete_widget(&mut self, id: u32) {
        self.theme
            .layout_mut(self.pages.edit)
            .retain(|w| w.id != id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.mark_dirty();
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        let max_width = (ui.available_width() - 320.0).max(260.0);
        egui::Panel::right("right")
            .frame(panel(PANEL, 15, 12))
            .default_size(280.0)
            .min_size(260.0)
            .max_size(max_width)
            .resizable(true)
            .show(ui, |ui| {
                title(ui, "\u{e9e9}", "Inspector");
                ui.separator();
                egui::ScrollArea::vertical().id_salt(("inspector", self.pages.edit, self.selected)).show(ui, |ui| {
                    if let Some(id) = self.selected {
                        if let Some(w) = self.theme.layout_mut(self.pages.edit).iter_mut().find(|w| w.id == id) {
                            if inspect_widget(ui, w, &self.sample) {
                                self.mark_dirty();
                            }
                            ui.add_space(6.0);
                            if ui.add(egui::Button::new(RichText::new("\u{e74d}   Delete widget").color(DANGER))).clicked() {
                                self.delete_widget(id);
                            }
                        } else {
                            self.selected = None;
                        }
                    } else {
                        ui.add_space(4.0);
                        panel(TOOLBAR, 14, 14).corner_radius(9).stroke((1.0, LINE)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("\u{e7c9}").color(ACCENT).size(22.0));
                            ui.label(RichText::new("Select a widget").heading());
                            ui.weak("Choose a widget in the list or on the canvas to edit its properties.");
                        });
                    }

                    section(ui, "Display settings");
                    ui.label("JPEG quality");
                    ui.spacing_mut().slider_width = (ui.available_width() - 65.0).max(95.0);
                    if ui.add(egui::Slider::new(&mut self.theme.jpeg_quality, 40..=100)).changed() {
                        self.mark_dirty();
                    }
                    if ui.add(egui::Button::new("\u{e838}   Open themes folder").frame(false))
                        .on_hover_text(self.theme_dir.display().to_string()).clicked() {
                        self.open_theme_folder();
                    }
                    if self.selected.is_none() {
                        section(ui, "Quick controls");
                        egui::Grid::new("controls").spacing([18.0, 9.0]).show(ui, |ui| {
                            for (label, action) in [("Move", "Drag widget"), ("Resize", "Drag handles"), ("Undo", "Ctrl + Z"), ("Save", "Ctrl + S")] {
                                ui.weak(label);
                                ui.label(action);
                                ui.end_row();
                            }
                        });
                    }
                });
            });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(CANVAS))
            .show(ui, |ui| {
                panel(PANEL, 12, 10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let width = ui.available_width();
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let name = if width >= 335.0 {
                            "Smart pages"
                        } else {
                            "Pages"
                        };
                        if ui
                            .button(RichText::new(name).color(ACCENT))
                            .on_hover_text("Create or configure smart pages")
                            .clicked()
                        {
                            self.pages.open = true;
                        }
                        if width > 412.0 {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!("{} × {}", self.renderer.w, self.renderer.h))
                                    .color(MUTED),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().button_padding.x = 6.0;
                            for d in [270, 180, 90, 0] {
                                if option(ui, self.theme.rotation == d, &format!("{d}°"), 42.0) {
                                    self.apply_rotation(d);
                                }
                            }
                            if width > 515.0 {
                                ui.label(RichText::new("Rotation  ").color(MUTED));
                            }
                        });
                    });
                    self.page_strip(ui);
                });
                let workspace = ui.available_rect_before_wrap();
                ui.painter().image(
                    self.dots.id(),
                    workspace,
                    egui::Rect::from_min_size(egui::Pos2::ZERO, workspace.size() / 20.0),
                    Color32::WHITE,
                );
                let avail = workspace.shrink(22.0).size();
                let (cw, ch) = (self.renderer.w as f32, self.renderer.h as f32);
                let scale = (avail.x / cw).min(avail.y / ch).clamp(0.25, 2.0);
                let size = Vec2::new(cw * scale, ch * scale);
                let rect = egui::Rect::from_center_size(workspace.center(), size);
                ui.painter().rect(
                    rect.expand(7.0),
                    8,
                    Color32::from_rgb(7, 8, 11),
                    (1.0, LINE),
                    egui::StrokeKind::Inside,
                );
                ui.painter()
                    .rect_stroke(rect, 0, (1.0, LINE), egui::StrokeKind::Outside);
                let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());

                if let Some(tex) = &self.preview {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().rect_filled(rect, 4.0, Color32::BLACK);
                }

                // widget outlines — always in un-rotated user space
                const DOT: f32 = 7.0; // handle dot size (screen px)
                let dot_pos = |r: egui::Rect, z: Zone| -> egui::Pos2 {
                    match z {
                        Zone::NW => r.left_top(),
                        Zone::N => r.center_top(),
                        Zone::NE => r.right_top(),
                        Zone::E => r.right_center(),
                        Zone::SE => r.right_bottom(),
                        Zone::S => r.center_bottom(),
                        Zone::SW => r.left_bottom(),
                        Zone::W => r.left_center(),
                        Zone::Interior => r.center(),
                    }
                };
                for w in self.theme.layout(self.pages.edit) {
                    let r = egui::Rect::from_min_size(
                        rect.min + Vec2::new(w.x * scale, w.y * scale),
                        Vec2::new(w.w * scale, w.h * scale),
                    );
                    let sel = self.selected == Some(w.id);
                    if !sel && !(w.visible && resp.hovered() && ui.rect_contains_pointer(r)) {
                        continue;
                    }
                    let col = if sel {
                        ACCENT
                    } else {
                        Color32::from_rgba_unmultiplied(120, 120, 140, 90)
                    };
                    ui.painter().rect_stroke(
                        r,
                        2.0,
                        (if sel { 2.0 } else { 1.0 }, col),
                        egui::StrokeKind::Inside,
                    );
                    if sel {
                        // 8 resize dots: corners + edge midpoints
                        for z in [
                            Zone::NW,
                            Zone::N,
                            Zone::NE,
                            Zone::E,
                            Zone::SE,
                            Zone::S,
                            Zone::SW,
                            Zone::W,
                        ] {
                            let c = dot_pos(r, z);
                            ui.painter().rect_filled(
                                egui::Rect::from_center_size(c, Vec2::splat(DOT)),
                                1.5,
                                col,
                            );
                        }
                    }
                }

                // hit-test: selected widget gets all 9 zones; other widgets
                // only the interior (move). Topmost wins.
                let hz = (8.0 / scale).clamp(4.0, 14.0); // edge grab, canvas px
                let sel_id = self.selected;
                let widgets = self.theme.layout(self.pages.edit);
                let hit_test = move |cx: f32, cy: f32| -> Option<(u32, Zone)> {
                    if let Some(id) = sel_id
                        && let Some(w) = widgets.iter().find(|w| w.id == id)
                        && let Some(z) = zone_of(w, cx, cy, hz)
                    {
                        return Some((id, z));
                    }
                    for w in widgets.iter().rev() {
                        if w.visible && cx >= w.x && cx <= w.x + w.w && cy >= w.y && cy <= w.y + w.h
                        {
                            return Some((w.id, Zone::Interior));
                        }
                    }
                    None
                };
                let canvas_pos =
                    |pos: egui::Pos2| ((pos.x - rect.min.x) / scale, (pos.y - rect.min.y) / scale);

                // cursor feedback: during drag use the drag zone, else hover zone
                let hover_zone = if let Some((_, z)) = self.drag_mode {
                    Some(z)
                } else {
                    ui.ctx()
                        .input(|i| i.pointer.latest_pos())
                        .filter(|p| rect.contains(*p))
                        .and_then(|p| {
                            let (cx, cy) = canvas_pos(p);
                            hit_test(cx, cy).map(|(_, z)| z)
                        })
                };
                if let Some(z) = hover_zone
                    && (resp.hovered() || resp.dragged())
                {
                    ui.ctx().set_cursor_icon(z.cursor());
                }

                // drag start → pick widget + zone, hit-tested at the *press
                // origin* (before the pointer crossed the drag threshold)
                if resp.drag_started() {
                    let origin = ui
                        .ctx()
                        .input(|i| i.pointer.press_origin())
                        .or_else(|| resp.interact_pointer_pos());
                    if let Some(pos) = origin {
                        let (cx, cy) = canvas_pos(pos);
                        self.drag_mode = hit_test(cx, cy);
                        if let Some((id, _)) = self.drag_mode {
                            self.selected = Some(id);
                        }
                    }
                }

                // click → select topmost
                if resp.clicked()
                    && let Some(pos) = resp.interact_pointer_pos()
                {
                    let (cx, cy) = canvas_pos(pos);
                    self.selected = hit_test(cx, cy).map(|(id, _)| id);
                }

                // drag → move or 8-way resize. drag_delta() is already the
                // per-frame delta — do NOT subtract it again.
                if resp.dragged() {
                    let inc = resp.drag_delta() / scale;
                    if let Some((id, z)) = self.drag_mode {
                        const MINW: f32 = 20.0;
                        const MINH: f32 = 16.0;
                        let now = self.now_secs();
                        if let Some(w) = self
                            .theme
                            .layout_mut(self.pages.edit)
                            .iter_mut()
                            .find(|w| w.id == id)
                        {
                            match z {
                                Zone::Interior => {
                                    w.x = (w.x + inc.x).max(-w.w + 20.0).min(cw - 20.0);
                                    w.y = (w.y + inc.y).max(-w.h + 20.0).min(ch - 20.0);
                                }
                                z => {
                                    let (mut x, mut y, mut ww, mut hh) = (w.x, w.y, w.w, w.h);
                                    if matches!(z, Zone::W | Zone::NW | Zone::SW) {
                                        let nx = (x + inc.x).clamp(0.0, (x + ww - MINW).max(0.0));
                                        ww += x - nx;
                                        x = nx;
                                    }
                                    if matches!(z, Zone::E | Zone::NE | Zone::SE) {
                                        ww = (ww + inc.x).clamp(MINW, (cw - x).max(MINW));
                                    }
                                    if matches!(z, Zone::N | Zone::NW | Zone::NE) {
                                        let ny = (y + inc.y).clamp(0.0, (y + hh - MINH).max(0.0));
                                        hh += y - ny;
                                        y = ny;
                                    }
                                    if matches!(z, Zone::S | Zone::SE | Zone::SW) {
                                        hh = (hh + inc.y).clamp(MINH, (ch - y).max(MINH));
                                    }
                                    w.x = x;
                                    w.y = y;
                                    w.w = ww;
                                    w.h = hh;
                                    // box resize drives the font: scale font_size
                                    // so the current text fills the new box.
                                    // (bar widgets: box = bar dims, text is capped
                                    // to bar height — no font scaling)
                                    let txt = if w.bar || w.fit_text {
                                        String::new()
                                    } else {
                                        w.text(&self.sample, now)
                                    };
                                    if !txt.is_empty() {
                                        let (tw, th) = self.renderer.text_size(
                                            &txt,
                                            w.font_size.max(6.0),
                                            w.typeface,
                                        );
                                        if tw > 0.0 && th > 0.0 {
                                            let s = ((w.w - 16.0) / tw)
                                                .min((w.h - 10.0) / th)
                                                .clamp(0.05, 20.0);
                                            w.font_size = (w.font_size * s).clamp(6.0, 400.0);
                                        }
                                    }
                                }
                            }
                            self.mark_dirty();
                        }
                    }
                } else {
                    self.drag_mode = None;
                }
            });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status")
            .frame(panel(TOOLBAR, 15, 5))
            .resizable(false)
            .show(ui, |ui| {
                let s = &self.sample;
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(9.0), egui::Sense::hover());
                    ui.painter().circle_filled(
                        dot.center(),
                        4.0,
                        if s.alive { ACCENT } else { WARNING },
                    );
                    if s.alive {
                        ui.small("Sensors live");
                        ui.separator();
                        for (key, value) in [
                            ("CPU", format!("{:.1}°C", s.cpu_tctl)),
                            ("GPU", format!("{:.1}°C", s.gpu_temp)),
                            ("CPU load", format!("{:.0}%", s.cpu_load)),
                            ("Power", format!("{:.0} W", s.cpu_power)),
                        ] {
                            ui.label(RichText::new(key).small().color(MUTED));
                            ui.label(RichText::new(value).monospace().size(12.5));
                            ui.add_space(4.0);
                        }
                    } else {
                        ui.colored_label(WARNING, "Waiting for sensors");
                    }
                    if let Some(engine) = &self.engine {
                        let st = engine.stats();
                        if st.connected {
                            ui.small(format!(
                                "{} live • {} frames • {:.0} KB",
                                st.port,
                                st.frames_sent,
                                st.last_jpeg_bytes as f32 / 1024.0
                            ));
                        } else {
                            ui.colored_label(DANGER, format!("Disconnected {}", st.last_err));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.checkbox(&mut self.autorun, "Run on startup").changed() {
                            match crate::startup::set(self.autorun) {
                                Ok(()) => {
                                    self.status = format!(
                                        "Startup {}",
                                        if self.autorun { "enabled" } else { "disabled" }
                                    );
                                }
                                Err(e) => {
                                    self.autorun = !self.autorun;
                                    self.status = format!("Startup failed: {e}");
                                }
                            }
                        }
                        if !self.status.is_empty() {
                            ui.separator();
                            ui.add(
                                egui::Label::new(RichText::new(&self.status).small().color(MUTED))
                                    .truncate(),
                            )
                            .on_hover_text(&self.status);
                        }
                    });
                });
            });
    }
}

fn inspect_widget(ui: &mut egui::Ui, w: &mut Widget, sample: &SysSample) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(w.kind.label()).heading().color(ACCENT));
        ui.weak(format!("#{}", w.id));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ch |= ui.checkbox(&mut w.visible, "Visible").changed();
        });
    });
    section(ui, "Position & size");
    egui::Grid::new("bounds")
        .num_columns(4)
        .min_col_width(17.0)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            for (a, b, first, second) in [
                ("X", "Y", &mut w.x, &mut w.y),
                ("W", "H", &mut w.w, &mut w.h),
            ] {
                for (label, value) in [(a, first), (b, second)] {
                    ui.weak(label);
                    ch |= ui
                        .add_sized([78.0, 28.0], egui::DragValue::new(value).speed(1.0))
                        .changed();
                }
                ui.end_row();
            }
        });
    section(ui, "Typography");
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("typeface")
            .selected_text(format!("{:?}", w.typeface))
            .show_ui(ui, |ui| {
                use Typeface::*;
                for face in [Regular, Bold, Light, Mono, Condensed, Serif] {
                    ch |= ui
                        .selectable_value(&mut w.typeface, face, format!("{face:?}"))
                        .changed();
                }
            });
        ch |= ui.checkbox(&mut w.shadow, "Shadow").changed();
    });
    ch |= ui
        .add(
            egui::Slider::new(&mut w.font_size, 8.0..=220.0)
                .clamping(egui::SliderClamping::Edits)
                .text("Size (px)"),
        )
        .changed();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (align, label) in [
            (Align::Left, "Left"),
            (Align::Center, "Center"),
            (Align::Right, "Right"),
        ] {
            if option(ui, w.align == align, label, 70.0) && w.align != align {
                w.align = align;
                ch = true;
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Text color");
        ch |= swatch(ui, &mut w.color);
    });
    if !w.bar {
        ch |= ui
            .checkbox(&mut w.fit_text, "Fit text inside box")
            .changed();
    }

    section(ui, "Content");
    ch |= ui.checkbox(&mut w.show_unit, "Show unit").changed();
    ch |= ui
        .add(egui::Slider::new(&mut w.decimals, 0..=2).text("Decimals"))
        .changed();
    match &mut w.kind {
        WidgetKind::Clock => {
            ch |= ui.checkbox(&mut w.clock_seconds, "Show seconds").changed();
            ch |= ui.checkbox(&mut w.clock_12h, "12-hour clock (AM/PM)").changed();
            ch |= ui.checkbox(&mut w.calendar_panel, "GT clock & date panel").changed();
        }
        WidgetKind::RamUsed | WidgetKind::GpuVramUsed => {
            ch |= ui
                .checkbox(&mut w.bar_show_total, "Include total (used / total)")
                .changed();
        }
        WidgetKind::CustomText { text } => {
            ui.label("Text");
            ch |= ui
                .add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY))
                .changed();
        }
        WidgetKind::CpuName | WidgetKind::GpuName => {
            ui.label("Label");
            ui.horizontal(|ui| {
                ch |= ui
                    .add(
                        egui::TextEdit::singleline(&mut w.text_override)
                            .hint_text("Auto-detected name")
                            .desired_width(145.0),
                    )
                    .changed();
                if ui.button("Reset").clicked() {
                    w.text_override.clear();
                    ch = true;
                }
            });
        }
        _ => {}
    }

    if let Some(cat) = w.kind.sensor_cat() {
        let list = sample.sensor_list(cat);
        let sel = w
            .sensor_idx
            .checked_sub(1)
            .and_then(|i| list.get(i))
            .map_or("Auto", |e| e.0.as_str());
        ui.label("Sensor");
        egui::ComboBox::from_id_salt(("sensor_pick", w.id))
            .width(ui.available_width() - 8.0)
            .truncate()
            .selected_text(sel)
            .show_ui(ui, |ui| {
                ch |= ui.selectable_value(&mut w.sensor_idx, 0, "Auto").changed();
                for (i, (name, _)) in list.iter().enumerate() {
                    ch |= ui
                        .selectable_value(&mut w.sensor_idx, i + 1, name)
                        .changed();
                }
            })
            .response
            .on_hover_text(sel);
    }
    if w.supports_bar() {
        section(ui, "Progress bar");
        ch |= ui.checkbox(&mut w.bar, "Enable bar mode").changed();
        if w.bar {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (shape, label) in [
                    (BarShape::Linear, "Line"),
                    (BarShape::Ring, "Ring"),
                    (BarShape::Segments, "Segments"),
                ] {
                    if option(ui, w.bar_shape == shape, label, 62.0) && w.bar_shape != shape {
                        w.bar_shape = shape;
                        ch = true;
                    }
                }
            });
            ui.weak("Fill by value");
            ui.horizontal(|ui| {
                for (color, label) in w.bar_fill.iter_mut().zip(["<25%", "<50%", "<75%", "≥75%"])
                {
                    ui.vertical(|ui| {
                        ch |= ui.color_edit_button_srgb(color).changed();
                        ui.small(label);
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.label("Track");
                ch |= ui.color_edit_button_srgb(&mut w.bar_bg).changed();
                if w.bar_shape == BarShape::Linear {
                    ui.label("Border");
                    ch |= ui.color_edit_button_srgb(&mut w.bar_border).changed();
                }
            });
            if w.bar_shape == BarShape::Linear {
                ch |= ui.checkbox(&mut w.bar_rounded, "Rounded corners").changed();
            }
            ch |= ui.checkbox(&mut w.bar_label, "Show label").changed();
            if w.bar_label && w.supports_bar_totals() {
                ch |= ui
                    .checkbox(&mut w.bar_real_value, "Show GB instead of %")
                    .changed();
                ch |= ui
                    .add_enabled(
                        w.bar_real_value,
                        egui::Checkbox::new(&mut w.bar_show_total, "Include total (used / total)"),
                    )
                    .changed();
            }
        }
    }
    ch
}

fn pick_media(label: &str, extensions: &[&str]) -> Option<String> {
    rfd::FileDialog::new()
        .add_filter(label, extensions)
        .pick_file()
        .map(|path| path.to_string_lossy().into_owned())
}

fn media_row(ui: &mut egui::Ui, path: &str) -> bool {
    ui.horizontal(|ui| {
        let pick = ui.add(tool(FOLDER)).on_hover_text("Change file").clicked();
        ui.add_sized(
            [174.0, 28.0],
            egui::Label::new(short_path(path))
                .halign(egui::Align::Min)
                .truncate(),
        )
        .on_hover_text(path);
        pick
    })
    .inner
}

// Fixed row width keeps the locked sidebar independent of its contents.
fn widget_row(ui: &mut egui::Ui, w: &Widget, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(184.0, 34.0), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let painter = ui.painter();
    if selected || response.hovered() {
        painter.rect_filled(rect, 6, if selected { SELECTED } else { FIELD });
    }
    let icon = match &w.kind {
        _ if !w.visible => "\u{ed1a}",
        _ if w.bar && w.bar_shape == BarShape::Ring => "\u{ecca}",
        _ if w.bar => "\u{e9d2}",
        WidgetKind::Clock => "\u{e823}",
        WidgetKind::CustomText { .. } | WidgetKind::CpuName | WidgetKind::GpuName => "\u{e8d2}",
        WidgetKind::CpuTemp | WidgetKind::GpuTemp | WidgetKind::CpuDieTemp => "°C",
        _ => "\u{e9d9}",
    };
    let label = match &w.kind {
        WidgetKind::CustomText { text } if !text.is_empty() => text.as_str(),
        _ => w.kind.label(),
    };
    let mid = rect.center().y;
    painter.text(
        egui::pos2(rect.left() + 17.0, mid),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(15.0),
        if selected { ACCENT } else { MUTED },
    );
    let id = painter.text(
        egui::pos2(rect.right() - 7.0, mid),
        egui::Align2::RIGHT_CENTER,
        format!("#{}", w.id),
        egui::FontId::proportional(12.0),
        MUTED,
    );
    let mut inner = rect;
    inner.min.x += 33.0;
    inner.max.x = (id.left() - 5.0).max(inner.min.x);
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let color = if selected {
        ACCENT
    } else if w.visible {
        TEXT
    } else {
        MUTED
    };
    row.add(
        egui::Label::new(RichText::new(label).color(color))
            .selectable(false)
            .truncate(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!(
            "{label}{} • #{}",
            if w.bar { " bar" } else { "" },
            w.id
        ))
        .clicked()
}

impl eframe::App for EditorApp {
    /// Non-painting logic: runs even when the window is hidden, so the
    /// device keeps receiving frames while minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.stop.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // frame-start snapshot — undo restore point if this frame's ui
        // pass opens a new edit burst (theme serialize is ~50µs, trivial)
        if self.pre_frame_json.is_none()
            && (self.pages.open || self.last_mutation.elapsed() > Duration::from_millis(700))
        {
            self.pre_frame_json = serde_json::to_string(&self.theme).ok();
        }

        // Ctrl+Z — but never while a text field owns the keyboard, where
        // egui's own in-field undo must win
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing
            && self.pending.is_none()
            && self.gallery.is_none()
            && self.confirm_delete.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Z) && i.modifiers.ctrl && !i.modifiers.shift)
        {
            self.undo();
        }

        // The standalone editor shares a sample across the preview, inspector
        // and status bar. A mouse move alone never requires a new texture.
        let feed_gen = self.feed.generation();
        let fresh = feed_gen != self.last_gen;
        if fresh {
            self.sample = self.feed.latest();
            self.last_gen = feed_gen;
        }
        if let Some(s) = &self.theme.smart {
            let tick = Instant::now();
            if fresh {
                self.pages.live.update(s, tick, self.sample.smart_loads());
            } else {
                self.pages.live.expire(tick);
            }
        }
        let animated = matches!(
            self.bg.src,
            Some(crate::background::Bg::Animated { .. })
                | Some(crate::background::Bg::Video { .. })
        );
        let now = self.now_secs();
        let second = now as u32;
        let heartbeat =
            self.engine.is_some() && self.last_frame_at.elapsed() > Duration::from_millis(800);
        if self.dirty_render
            || readings_changed(
                self.theme.layout(self.pages.edit),
                fresh,
                self.last_second,
                second,
            )
            || heartbeat
            || self.bg.advance_pending()
        {
            self.dirty_render = false;
            self.last_second = second;
            self.render_tick(ctx, now);
        }

        // live-preview channel — NOT autosave. While edits are uncommitted,
        // the dirty theme streams to `_editing.json` (heartbeat-refreshed so
        // the headless can trust its freshness); the real theme file is
        // written only by an explicit Save. Crash → file goes stale in
        // seconds → the LCD reverts to the last saved state.
        if (self.dirty_save || self.pages.pin)
            && self.last_preview.elapsed() > Duration::from_millis(1500)
        {
            let pin = self.pages.pin.then_some(self.pages.edit);
            if let Ok(j) = self.theme.preview_json(pin) {
                if let Err(e) =
                    crate::theme::write_document(&self.theme_dir.join("_editing.json"), &j)
                {
                    self.status = format!("Preview failed: {e}");
                }
            }
            self.last_preview = Instant::now();
        }

        // closing with unsaved changes → confirm instead of losing work.
        // Re-cancels on EVERY close request while dirty — otherwise a
        // second X click with the dialog open would slip past it.
        if self.dirty_save && ctx.input(|i| i.viewport().close_requested()) {
            self.pages.open = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if self.pending.is_none() {
                self.pending = Some(PendingAction::Close);
            }
        }

        if self.pending.is_none()
            && self.confirm_delete.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::S) && i.modifiers.ctrl)
        {
            self.save_now();
        }

        ctx.request_repaint_after(if animated {
            Duration::from_millis(66)
        } else {
            Duration::from_millis(250)
        });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.top_bar(ui);
        self.status_bar(ui);
        self.left_panel(ui);
        self.right_panel(ui);
        self.canvas(ui);
        if self.pages.open && self.pending.is_none() {
            self.smart_dialog(ui.ctx());
        }
        if self.confirm_delete.is_none() {
            self.gallery(ui.ctx());
        }
        // modals last — they must paint above everything else
        self.unsaved_dialog(ui.ctx());
        self.delete_dialog(ui.ctx());
        if self.dirty_render {
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(eng) = &self.engine {
            eng.shutdown();
        }
    }
}

fn short_path(p: &str) -> String {
    PathBuf::from(p)
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string())
}

fn readings_changed(widgets: &[Widget], fresh: bool, previous: u32, now: u32) -> bool {
    if !fresh && previous == now {
        return false;
    }
    widgets.iter().any(|w| {
        w.visible
            && match w.kind {
                WidgetKind::Clock if w.clock_seconds => previous != now,
                WidgetKind::Clock => previous / 60 != now / 60,
                _ => fresh && !w.is_static(),
            }
    })
}

fn file_stem(path: &std::path::Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn last_saved_theme() -> (Theme, String) {
    crate::theme::last_theme_path()
        .and_then(|p| Theme::load(&p).map(|t| (t, file_stem(&p))))
        .unwrap_or_default()
}

impl Drop for EditorApp {
    fn drop(&mut self) {
        // never leave a stale live-preview behind — a crash would make it
        // look like discarded edits resurrected
        self.discard_preview();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_tracks_only_visible_dynamic_values() {
        let mut items = [
            Widget::new(1, WidgetKind::Clock),
            Widget::new(2, WidgetKind::CpuTemp),
        ];
        assert!(!readings_changed(&items, false, 21, 21));
        assert!(readings_changed(&items, true, 21, 21));
        assert!(readings_changed(&items, false, 21, 22));
        items[0].clock_seconds = false;
        items[1].visible = false;
        assert!(!readings_changed(&items, true, 21, 22));
        assert!(readings_changed(&items, false, 59, 60));
        assert!(readings_changed(&items, false, 86399, 0));
        items[1] = Widget::new(2, WidgetKind::CpuName);
        items[1].text_override = "CPU".into();
        assert!(!readings_changed(&items, true, 21, 22));
    }

    #[test]
    fn inspecting_widgets_preserves_saved_values() {
        let ctx = egui::Context::default();
        install(&ctx);
        let sample = SysSample::default();
        for (_, kind) in WidgetKind::ALL {
            let mut w = Widget::new(7, kind.clone());
            w.font_size = 275.0; // A drag-resized box can exceed the slider range.
            w.bar = w.supports_bar();
            let before = serde_json::to_string(&w).unwrap();
            let mut output = ctx.run_ui(Default::default(), |ui| {
                ui.set_width(230.0);
                assert!(!inspect_widget(ui, &mut w, &sample));
            });
            output.textures_delta.clear();
            assert_eq!(before, serde_json::to_string(&w).unwrap());
        }
    }
}
