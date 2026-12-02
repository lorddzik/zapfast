use crate::app::App;
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme::{self, Icon};

pub(super) fn show(app: &mut App, ctx: &egui::Context) {
    let palette = app.palette;
    let locale = app.locale;
    let Some(preview) = app.pdf_preview.as_mut() else {
        return;
    };
    preview.receive(ctx);
    let screen = ctx.content_rect();
    let width = (screen.width() - 70.0).clamp(200.0, 880.0);
    let height = (screen.height() - 128.0).max(100.0);
    let popup = egui::Modal::new(egui::Id::new("pdf-preview"))
        .frame(super::widgets::menu_frame(&palette))
        .show(ctx, |ui| {
            ui.set_width(width);
            let close = ui
                .horizontal(|ui| {
                    theme::icon(ui, Icon::FileText, 19.0, palette.accent);
                    ui.add_sized(
                        [(ui.available_width() - 34.0).max(1.0), 24.0],
                        egui::Label::new(egui::RichText::new(&preview.name).strong()).truncate(),
                    );
                    theme::icon_button(
                        ui,
                        Icon::X,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Close"),
                    )
                    .clicked()
                })
                .inner;
            ui.separator();
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!preview.loading && preview.index > 0, |ui| {
                    if theme::icon_button(
                        ui,
                        Icon::ChevronLeft,
                        18.0,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Previous page"),
                    )
                    .clicked()
                    {
                        preview.step(-1);
                    }
                });
                if preview.count > 0 {
                    theme::text(
                        ui,
                        format!("{} / {}", preview.index + 1, preview.count),
                        theme::medium(13.0),
                        palette.text,
                    );
                }
                ui.add_enabled_ui(
                    !preview.loading && preview.index + 1 < preview.count,
                    |ui| {
                        if theme::icon_button(
                            ui,
                            Icon::ChevronRight,
                            18.0,
                            palette.secondary,
                            palette.text,
                            &gettext(locale, "Next page"),
                        )
                        .clicked()
                        {
                            preview.step(1);
                        }
                    },
                );
            });
            if preview.loading {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    ui.spinner();
                    ui.label(gettext(locale, "Loading PDF…"));
                    ui.add_space(28.0);
                });
            } else if let Some(error) = preview.error {
                ui.label(gettext(locale, error));
            } else if let Some(texture) = &preview.texture {
                egui::ScrollArea::vertical()
                    .id_salt(preview.index)
                    .max_height(height)
                    .show(ui, |ui| {
                        let size = texture.size_vec2();
                        let scale = (ui.available_width() / size.x).min(1.0);
                        ui.vertical_centered(|ui| {
                            ui.add(
                                egui::Image::new((texture.id(), size * scale))
                                    .alt_text(gettext(locale, "PDF page")),
                            );
                        });
                    });
            }
            close
        });
    if popup.inner || popup.should_close() {
        app.actions.push(Action::ClosePdfPreview);
    }
}
