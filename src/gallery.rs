//! A snapshot of the saved themes at gallery open time, plus the factory designs.
use crate::background::BgEngine;
use crate::editor_style::{
    ACCENT, CANVAS, DANGER, LINE, MUTED, TOOLBAR, TRASH, dialog, title, tool,
};
use crate::presets::{GALLERY, Preset};
use crate::render::Renderer;
use crate::sensors::SysSample;
use crate::theme::{Background, Theme};
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone)]
pub enum Source {
    Saved(PathBuf),
    Original(&'static Preset),
}

impl Source {
    fn name(&self) -> &str {
        match self {
            Self::Saved(path) => path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default(),
            Self::Original(preset) => preset.name,
        }
    }
}

/// What a tile click wants — opening a theme, or deleting a saved one.
pub enum GalleryAction {
    Open(Source),
    Delete(PathBuf),
}

struct Tile {
    source: Source,
    pages: usize,
    texture: Option<TextureHandle>,
    note: &'static str,
}

/// One flat grid: every saved theme plus every factory original, always.
/// Duplicated names are fine — the saved copy is the editable file while
/// the original stays a pristine template (captioned "Original"), and
/// clicking it mints "<name> 2" rather than touching the copy.
fn catalog(files: &[PathBuf]) -> Vec<Tile> {
    let saved = files.iter().cloned().map(Source::Saved);
    let originals = GALLERY.iter().map(Source::Original);
    saved
        .chain(originals)
        .map(|source| Tile {
            source,
            pages: 1,
            texture: None,
            note: "Loading…",
        })
        .collect()
}

type Preview = Result<(ColorImage, &'static str, usize), &'static str>;

fn preview(source: &Source, r: &mut Renderer, sample: &SysSample, now: f64) -> Preview {
    let (img, note, pages) = match source {
        Source::Original(preset) => (
            image::load_from_memory(preset.preview).map_err(|_| "Preview unavailable")?,
            "Original",
            1,
        ),
        Source::Saved(path) => {
            let t = Theme::load(path).ok_or("Cannot read theme")?;
            let (w, h) = t.canvas_size();
            if (r.w, r.h) != (w, h) {
                r.resize(w, h);
            }
            let mut bg = BgEngine::new(w, h);
            let note = if bg.set_preview(&t.background).is_err() {
                bg.set(&Background::default());
                "Missing image"
            } else if matches!(t.background, Background::Video { .. }) {
                "Video · layout only"
            } else {
                ""
            };
            r.draw_layered(&t.widgets, &mut bg, sample, now, true);
            let rgba = image::RgbaImage::from_raw(w as u32, h as u32, r.px.clone())
                .ok_or("Preview unavailable")?;
            (
                image::DynamicImage::ImageRgba8(rgba),
                note,
                1 + t.smart.as_ref().map_or(0, |s| s.pages.len()),
            )
        }
    };
    let small = img.thumbnail(320, 240).into_rgba8();
    let size = [small.width() as usize, small.height() as usize];
    Ok((
        ColorImage::from_rgba_unmultiplied(size, &small),
        note,
        pages,
    ))
}

pub struct Gallery {
    pub open: bool,
    tiles: Vec<Tile>,
    pending: mpsc::Receiver<(usize, Preview)>,
    search: String,
}

impl Gallery {
    pub fn new(files: &[PathBuf], sample: SysSample, now: f64) -> Self {
        let tiles = catalog(files);
        let sources: Vec<_> = tiles.iter().map(|t| t.source.clone()).collect();
        // Decode one theme at a time. Closing the gallery drops the receiver
        // and stops the worker without waiting on disk I/O in the UI thread.
        let (tx, pending) = mpsc::sync_channel(3);
        std::thread::spawn(move || {
            let mut r = Renderer::new(640, 480);
            for (idx, source) in sources.iter().enumerate() {
                let result = preview(source, &mut r, &sample, now);
                if tx.send((idx, result)).is_err() {
                    break;
                }
            }
        });
        Self {
            open: true,
            tiles,
            pending,
            search: String::new(),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, current: &str) -> Option<GalleryAction> {
        loop {
            let (idx, result) = match self.pending.try_recv() {
                Ok(tile) => tile,
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(40));
                    break;
                }
                Err(mpsc::TryRecvError::Disconnected) => break,
            };
            let tile = &mut self.tiles[idx];
            match result {
                Ok((img, note, pages)) => {
                    tile.pages = pages;
                    tile.texture =
                        Some(ctx.load_texture(tile.source.name(), img, TextureOptions::LINEAR));
                    tile.note = note;
                }
                Err(note) => tile.note = note,
            }
        }

        let mut picked = None;
        let count = self.tiles.len();
        let (cols, rows) = if count > 6 { (4, 3) } else { (3, 2) };
        let viewport = ctx.content_rect();
        let width_limit = (viewport.width() - 124.0) / cols as f32;
        let height_limit = ((viewport.height() - 160.0) / rows as f32 - 48.0) / 0.75;
        let width = width_limit.min(height_limit).clamp(146.0, 256.0).floor();
        let height = (width * 0.75).floor();
        let grid_height = ((height + 48.0) * rows as f32).min(viewport.height() - 156.0);
        let response = dialog("gallery").show(ctx, |ui| {
            ui.set_width((width + 12.0) * cols as f32);
            ui.horizontal(|ui| {
                title(ui, "\u{e8a9}", "Theme gallery");
                ui.weak(format!("{count} themes"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(tool("\u{e711}"))
                        .on_hover_text("Close gallery")
                        .clicked()
                    {
                        self.open = false;
                    }
                    if !self.search.is_empty() && ui.small_button("Clear").clicked() {
                        self.search.clear();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Search themes…")
                            .margin(egui::Margin::symmetric(10, 5))
                            .desired_width(180.0),
                    );
                });
            });
            ui.weak("Open a saved theme or choose an original to create an editable copy.");
            ui.add_space(5.0);
            let query = self.search.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .id_salt(("themes", query.is_empty()))
                .max_height(grid_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(12.0, 10.0);
                    let mut visible = 0;
                    let mut filtered = self
                        .tiles
                        .iter()
                        .filter(|tile| {
                            query.is_empty() || tile.source.name().to_lowercase().contains(&query)
                        })
                        .peekable();
                    while filtered.peek().is_some() {
                        ui.horizontal(|ui| {
                            for tile in filtered.by_ref().take(cols) {
                                if let Some(action) =
                                    tile.button(ui, current, Vec2::new(width, height))
                                {
                                    picked = Some(action);
                                }
                                visible += 1;
                            }
                        });
                    }
                    if visible == 0 {
                        ui.weak("No matching themes");
                    }
                });
            ui.label(
                egui::RichText::new("Previews use sample readings.")
                    .small()
                    .color(MUTED),
            );
        });
        if response.should_close() {
            self.open = false;
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_one_flat_grid_of_saved_then_originals() {
        let paths = ["ORBIT.json", "Orbit 2.json", "custom.json"].map(PathBuf::from);
        let tiles = catalog(&paths);
        // everything is always visible: 3 saved + every factory original,
        // even though one saved theme shares the Orbit name
        assert_eq!(tiles.len(), paths.len() + GALLERY.len());
        assert!(matches!(&tiles[0].source, Source::Saved(path) if path == &paths[0]));
        assert_eq!(tiles[1].source.name(), "Orbit 2");
        assert_eq!(tiles[2].source.name(), "custom");
        assert!(
            tiles[paths.len()..]
                .iter()
                .all(|t| matches!(t.source, Source::Original(_)))
        );
        assert_eq!(catalog(&[]).len(), GALLERY.len());
    }
}

impl Tile {
    fn button(&self, ui: &mut egui::Ui, current: &str, size: Vec2) -> Option<GalleryAction> {
        let name = self.source.name();
        let active = matches!(self.source, Source::Saved(_)) && name.eq_ignore_ascii_case(current);
        let (rect, response) =
            ui.allocate_exact_size(size + Vec2::new(0.0, 38.0), egui::Sense::click());
        let image_rect = egui::Rect::from_min_size(rect.min, size);
        let painter = ui.painter();
        if !ui.is_rect_visible(rect) {
            return None;
        }
        painter.rect_filled(rect, 9, TOOLBAR);
        painter.rect_filled(image_rect, 8, CANVAS);
        if let Some(tex) = &self.texture {
            let size = tex.size_vec2();
            let scale = (image_rect.width() / size.x).min(image_rect.height() / size.y);
            let dst = egui::Rect::from_center_size(image_rect.center(), size * scale);
            egui::Image::new(tex).corner_radius(6).paint_at(ui, dst);
        } else {
            painter.text(
                image_rect.center(),
                egui::Align2::CENTER_CENTER,
                self.note,
                egui::FontId::proportional(14.0),
                ui.visuals().text_color(),
            );
        }
        if self.pages > 1 {
            let badge =
                egui::Rect::from_min_size(rect.min + Vec2::splat(6.0), egui::vec2(114.0, 23.0));
            painter.rect_filled(badge, 5, CANVAS);
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                format!("Smart  •  {} pages", self.pages),
                egui::FontId::proportional(12.5),
                ACCENT,
            );
        }
        let accent = ACCENT;
        let border = if active || response.hovered() {
            (1.5, accent)
        } else {
            (1.0, LINE)
        };
        painter.rect_stroke(rect, 9, border, egui::StrokeKind::Inside);
        let label = if self.texture.is_none() {
            ""
        } else {
            self.note
        };
        let caption = if active { "Active" } else { label };
        let y = rect.bottom() - 19.0;

        // delete affordance — bottom-right corner of the caption row, saved
        // themes only (factory originals are embedded, not files). The
        // currently-open theme is protected: deleting it would leave the
        // editor editing a ghost that Saving would resurrect.
        let saved_path = match &self.source {
            Source::Saved(p) => Some(p.clone()),
            Source::Original(_) => None,
        };
        let mut delete_clicked = false;
        let mut del_rect = egui::Rect::NOTHING;
        if saved_path.is_some() {
            del_rect = egui::Rect::from_min_size(
                egui::pos2(rect.right() - 33.0, y - 16.0),
                egui::vec2(32.0, 32.0),
            );
            let resp = ui.interact(
                del_rect,
                ui.scope_id().with(("del", name)),
                egui::Sense::click(),
            );
            let col = if active {
                ui.visuals().weak_text_color().gamma_multiply(0.35)
            } else if resp.hovered() {
                DANGER
            } else {
                ui.visuals().weak_text_color()
            };
            painter.text(
                del_rect.center(),
                egui::Align2::CENTER_CENTER,
                TRASH,
                egui::FontId::proportional(13.0),
                col,
            );
            if active {
                resp.on_hover_text("The open theme can't be deleted — switch to another first");
            } else {
                let resp = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!("Delete {name}"));
                delete_clicked = resp.clicked();
            }
        }

        // caption sits left of the trash icon when there is one
        let caption_right = if saved_path.is_some() {
            rect.right() - 34.0
        } else {
            rect.right() - 9.0
        };
        let note = painter.text(
            egui::pos2(caption_right, y),
            egui::Align2::RIGHT_CENTER,
            caption,
            egui::FontId::proportional(12.0),
            if active {
                accent
            } else {
                ui.visuals().weak_text_color()
            },
        );
        let clip = egui::Rect::from_min_max(rect.min, egui::pos2(note.left() - 5.0, rect.bottom()));
        painter.with_clip_rect(clip).text(
            egui::pos2(rect.left() + 9.0, y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(14.0),
            ui.visuals().strong_text_color(),
        );

        if delete_clicked {
            return Some(GalleryAction::Delete(saved_path.unwrap()));
        }
        // the tile-wide click must not fire when the press actually landed
        // on the delete corner — hit ordering of overlapping manual
        // interactions is not something to rely on
        let ptr_in_del = response
            .interact_pointer_pos()
            .is_some_and(|p| del_rect.contains(p));
        let open_clicked = response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name)
            .clicked()
            && !ptr_in_del;
        open_clicked.then(|| GalleryAction::Open(self.source.clone()))
    }
}
