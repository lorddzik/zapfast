//! The in-window PDF reader.

use egui::{Align, Layout, Rect, UiBuilder, Vec2, pos2, vec2};

use crate::app::App;
use crate::i18n::{Locale, gettext};
use crate::model::Action;
use crate::pdf::Preview;
use crate::theme::{self, Icon, Palette};

const GAP: f32 = 14.0;
const CONTROLS: f32 = 54.0;

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let palette = app.palette;
    let locale = app.locale;
    let Some(preview) = app.pdf_preview.as_mut() else {
        return;
    };
    preview.receive(ctx);

    let screen = ctx.content_rect();
    let id = egui::Id::unique(("pdf-preview", &preview.path));
    let mut actions = Vec::new();
    let modal = egui::Modal::new(id)
        .area(
            egui::Area::new(id)
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min),
        )
        .frame(egui::Frame::new().fill(palette.window))
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let header = Rect::from_min_size(screen.min, vec2(screen.width(), 54.0));
            let room = super::caption_room(ctx, header, 300.0);
            let inset = if theme::traffic_light_inset(ctx) > 0.0 {
                super::title_strip_height(ctx)
            } else {
                room.top
            };
            let header = header.translate(vec2(0.0, inset));
            let band = Rect::from_min_max(screen.min, header.max);
            ui.painter().rect_filled(band, 0.0, palette.panel);
            ui.painter()
                .hline(band.x_range(), band.bottom(), (1.0, palette.outline));
            super::caption_drag(ui, band);
            let bounds = Rect::from_min_max(
                header.min + vec2(12.0 + room.left, 5.0),
                header.max - vec2(12.0 + room.right, 5.0),
            );
            let mut top = ui.new_child(UiBuilder::new().max_rect(bounds));
            top.set_clip_rect(header.intersect(screen));
            top.allocate_ui_with_layout(
                bounds.size(),
                Layout::right_to_left(Align::Center),
                |ui| {
                    if icon(
                        ui,
                        &palette,
                        Icon::X,
                        &gettext(locale, "Back to chat (Esc)"),
                    ) {
                        actions.push(Action::ClosePdfPreview);
                    }
                    if icon(
                        ui,
                        &palette,
                        Icon::ExternalLink,
                        &gettext(locale, "Open with default PDF app"),
                    ) {
                        actions.push(Action::OpenPdfExternally);
                    }
                    if icon(ui, &palette, Icon::Download, &gettext(locale, "Save as…")) {
                        actions.push(Action::SaveAttachmentAs {
                            path: preview.path.clone(),
                            name: preview.name.clone(),
                        });
                    }
                    ui.separator();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        theme::icon(ui, Icon::FileText, 22.0, palette.accent);
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&preview.name).strong())
                                    .truncate(),
                            )
                            .on_hover_text(&preview.name);
                            if let Some((sender, at)) = &preview.sender {
                                let stamp = crate::util::event_time(locale, *at);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!("{sender} · {stamp}"))
                                            .small()
                                            .color(palette.secondary),
                                    )
                                    .truncate(),
                                );
                            }
                        });
                    });
                },
            );

            let stage = Rect::from_min_max(
                pos2(screen.left(), band.bottom().min(screen.bottom())),
                screen.max,
            );
            if preview.sizes.is_empty() || preview.error.is_some() {
                let mut message = ui.new_child(
                    UiBuilder::new()
                        .max_rect(stage)
                        .layout(Layout::top_down(Align::Center)),
                );
                message.add_space(stage.height() * 0.35);
                if let Some(error) = preview.error {
                    message.label(gettext(locale, error));
                } else {
                    message.spinner();
                    message.label(gettext(locale, "Loading PDF…"));
                }
            } else {
                draw_document(ui, stage, preview, locale, &palette);
            }
        });
    if modal.should_close() {
        actions.push(Action::ClosePdfPreview);
    }
    app.actions.extend(actions);
}

fn icon(ui: &mut egui::Ui, palette: &Palette, icon: Icon, label: &str) -> bool {
    let response = theme::icon_button(ui, icon, 19.0, palette.secondary, palette.text, label);
    theme::reveal_focus(&response);
    response.clicked()
}

fn draw_document(
    ui: &mut egui::Ui,
    stage: Rect,
    preview: &mut Preview,
    locale: Locale,
    palette: &Palette,
) {
    let reading = stage.with_max_x((stage.right() - CONTROLS).max(stage.left() + 1.0));
    let mut body = ui.new_child(
        UiBuilder::new()
            .max_rect(reading)
            .layout(Layout::top_down(Align::Min)),
    );
    body.set_clip_rect(reading);
    let viewport = reading.size();
    let first_size = preview.sizes[0];
    let fit = ((viewport.x - 2.0 * GAP) / first_size.x)
        .min((viewport.y - 2.0 * GAP) / first_size.y)
        .max(0.001);
    let scale = fit * preview.zoom;
    let offsets = page_offsets(&preview.sizes, scale);
    let widest = preview
        .sizes
        .iter()
        .map(|size| size.x * scale)
        .fold(0.0_f32, f32::max);
    let width = (widest + 2.0 * GAP).max(viewport.x - 10.0);
    let mut scroll = egui::ScrollArea::both()
        .id_salt("pdf-document")
        .auto_shrink([false; 2]);
    if let Some(index) = preview.jump.take() {
        scroll = scroll.vertical_scroll_offset((offsets[index] - GAP).max(0.0));
    }
    scroll.show_viewport(&mut body, |ui, view| {
        let origin = ui.cursor().min;
        let height = *offsets.last().unwrap();
        ui.set_min_size(vec2(width, height));
        let first = page_at(&offsets, view.top());
        let last = page_at(&offsets, view.bottom()).max(first);
        preview.index = if view.top() > 0.0 && view.bottom() >= height - 1.0 {
            last
        } else {
            page_at(&offsets, view.top() + view.height().min(120.0) * 0.45)
        };
        for index in first..=last {
            let size = preview.sizes[index] * scale;
            let rect =
                Rect::from_min_size(origin + vec2((width - size.x) / 2.0, offsets[index]), size);
            if let Some(Ok(texture)) = preview.pages.get(&index) {
                ui.put(
                    rect,
                    egui::Image::new((texture.id(), size)).alt_text(gettext(locale, "PDF page")),
                );
            } else {
                ui.painter().rect_filled(rect, 1.0, egui::Color32::WHITE);
                if let Some(Err(error)) = preview.pages.get(&index) {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        gettext(locale, error),
                        theme::regular(12.0),
                        egui::Color32::DARK_GRAY,
                    );
                } else {
                    ui.put(
                        Rect::from_center_size(rect.center(), Vec2::splat(20.0)),
                        egui::Spinner::new().color(egui::Color32::DARK_GRAY),
                    );
                }
            }
        }
        preview.request_visible(first..last + 1);
    });

    let rail = Rect::from_min_max(pos2(reading.right(), stage.top()), stage.max);
    ui.painter().rect_filled(rail, 0.0, palette.panel);
    ui.painter()
        .vline(rail.left(), rail.y_range(), (1.0, palette.outline));
    let mut controls = ui.new_child(
        UiBuilder::new()
            .max_rect(rail.shrink2(vec2(5.0, 7.0)))
            .layout(Layout::top_down(Align::Center)),
    );
    controls.set_clip_rect(rail);
    controls.add_space((rail.height() - 252.0).max(0.0) / 2.0);
    page_controls(&mut controls, preview, locale, palette);
}

fn page_controls(ui: &mut egui::Ui, preview: &mut Preview, locale: Locale, palette: &Palette) {
    let count = preview.sizes.len();
    let mut number = preview.index + 1;
    let number_field = ui
        .add(
            egui::DragValue::new(&mut number)
                .range(1..=count)
                .update_while_editing(false),
        )
        .on_hover_text(gettext(locale, "Go to page"));
    theme::reveal_focus(&number_field);
    if number_field.changed() {
        preview.jump = Some(number - 1);
    }
    theme::text(
        ui,
        count.to_string(),
        theme::regular(12.0),
        palette.secondary,
    )
    .on_hover_text(gettext(locale, "Total pages"));
    ui.separator();
    for (offset, symbol, label) in [
        (-1, Icon::ChevronUp, "Previous page"),
        (1, Icon::ChevronDown, "Next page"),
    ] {
        let next = preview.index.saturating_add_signed(offset);
        let enabled = next != preview.index && next < count;
        if ui
            .add_enabled_ui(enabled, |ui| {
                icon(ui, palette, symbol, &gettext(locale, label))
            })
            .inner
        {
            preview.jump = Some(next);
        }
    }
    ui.separator();
    for (factor, symbol, label) in [
        (1.25, Icon::Plus, "Zoom in"),
        (0.8, Icon::Minus, "Zoom out"),
        (1.0, Icon::Maximize, "Fit page"),
    ] {
        let zoom = if factor == 1.0 {
            1.0
        } else {
            (preview.zoom * factor).clamp(0.5, 3.0)
        };
        if ui
            .add_enabled_ui(zoom != preview.zoom, |ui| {
                icon(ui, palette, symbol, &gettext(locale, label))
            })
            .inner
        {
            preview.zoom = zoom;
            preview.jump = Some(preview.index);
        }
    }
}

fn page_offsets(sizes: &[Vec2], scale: f32) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(sizes.len() + 1);
    offsets.push(GAP);
    for size in sizes {
        offsets.push(offsets.last().unwrap() + size.y * scale + GAP);
    }
    offsets
}

fn page_at(offsets: &[f32], y: f32) -> usize {
    offsets
        .partition_point(|top| *top <= y)
        .saturating_sub(1)
        .min(offsets.len() - 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_view_displays_most_of_the_window_and_scrolls_across_pages() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(dir.path()),
            crate::settings::Settings::default(),
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let page = ctx.load_texture(
            "synthetic PDF page",
            egui::ColorImage::filled([400, 600], egui::Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        let texture_id = page.id();
        let mut preview = Preview::open(dir.path().join("fixture.pdf"), ctx.clone());
        preview.use_fixture_pages(vec![vec2(400.0, 600.0); 4], page);
        app.pdf_preview = Some(preview);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(1920.0, 1080.0));
        let frame = || egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        ctx.run_ui(frame(), |_| show(&mut app, &ctx))
            .textures_delta
            .clear();
        let mut output = ctx.run_ui(frame(), |_| show(&mut app, &ctx));
        output.textures_delta.clear();
        let painted = ctx
            .tessellate(output.shapes, output.pixels_per_point)
            .into_iter()
            .find_map(|clipped| match clipped.primitive {
                egui::epaint::Primitive::Mesh(mesh) if mesh.texture_id == texture_id => {
                    Some(mesh.calc_bounds().intersect(clipped.clip_rect))
                }
                _ => None,
            })
            .expect("the PDF page was drawn");
        assert!(painted.height() >= 0.75 * screen.height(), "{painted:?}");
        assert_eq!(app.pdf_preview.as_ref().unwrap().index, 0);
        app.pdf_preview.as_mut().unwrap().jump = Some(2);
        ctx.run_ui(frame(), |_| show(&mut app, &ctx))
            .textures_delta
            .clear();
        assert_eq!(app.pdf_preview.as_ref().unwrap().index, 2);
    }
}
