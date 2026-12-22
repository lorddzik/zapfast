//! Review staged files before sending them, without leaving the chat's composer.

use egui::{Align, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2, vec2};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use crate::app::{App, Pending, Staged};
use crate::model::Action;
use crate::theme::{self, Icon};

use super::focus::{Stop, TabStop};
use super::widgets;

const TILE: f32 = 56.0;

pub(super) fn editor_rect(ctx: &egui::Context, target: u64) -> Option<Rect> {
    ctx.data(|data| data.get_temp::<(u64, Rect)>(egui::Id::unique("attachment-editor-stage")))
        .and_then(|(selected, rect)| (selected == target).then_some(rect))
}

/// Keep each chat and account's file selection independent.
fn selection_key(app: &App) -> egui::Id {
    egui::Id::unique(("attachment-review", &app.account().id, &app.open_chat))
}

/// Resolve the selected attachment by identity after additions and removals.
fn selected(app: &App, ctx: &egui::Context) -> usize {
    let id = ctx.data(|data| data.get_temp::<u64>(selection_key(app)));
    app.pending
        .iter()
        .position(|item| Some(item.id) == id)
        .unwrap_or(0)
}

/// Re-resolve the selection when handling a click and while playing. A draft can
/// outlive the chat window, but its sound and decoded frames must not.
pub(crate) fn selected_video<'a>(app: &'a App, ctx: &egui::Context) -> Option<(u64, &'a Path)> {
    if !app.chat_view()
        || !super::conversation::reviewing_attachments(app, app.current_chat()?)
        || app.image_preview.is_some()
    {
        return None;
    }
    let staged = app.pending.get(selected(app, ctx))?;
    Some((staged.id, staged.item.video_path()?))
}

/// Keep both Enter and the Send button from consuming the caption during
/// inspection or after a bad MP4. Explicit documents keep their original bytes.
pub(super) fn video_ready(app: &App, ctx: &egui::Context) -> bool {
    if app.pending.is_empty() {
        return true;
    }
    let Some(item) = app.pending.get(selected(app, ctx)) else {
        return true;
    };
    let Some(path) = item.item.video_path() else {
        return true;
    };
    let info = file_info(ctx, item.id, path, true);
    info.get()
        .is_some_and(|info| info.video.is_some() || as_document(&item.item, path))
}

fn as_document(item: &Pending, path: &Path) -> bool {
    matches!(item, Pending::Document(_))
        || mime_guess2::from_path(path).first_raw() != Some("video/mp4")
}

/// Name a file without exposing its directory.
fn file_name(item: &Pending) -> String {
    match item {
        Pending::Picture { .. } => String::new(),
        Pending::File(path) | Pending::Document(path) => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

/// Only photos sent as photos may enter the cropper.
fn editable(item: &Pending) -> bool {
    match item {
        Pending::Picture { .. } => true,
        Pending::File(path) => Pending::is_picture_file(path),
        Pending::Document(_) => false,
    }
}

/// Reuses one bounded preview texture for a pasted picture, in its tile and on the stage.
fn image(ui: &egui::Ui, staged: &mut Staged) -> Option<egui::Image<'static>> {
    match &mut staged.item {
        Pending::Picture {
            width,
            height,
            rgba,
            texture,
        } => {
            if texture.is_none()
                && let Some(image) = &staged.preview
            {
                *texture = Some(ui.ctx().load_texture(
                    format!("pending-picture-{}", staged.id),
                    std::sync::Arc::clone(image),
                    egui::TextureOptions::LINEAR,
                ));
            }
            if texture.is_none() {
                // Larger buffers are resized by the backend before the UI sees them.
                if *width > crate::backend::picture_edit::PREVIEW_SIDE
                    || *height > crate::backend::picture_edit::PREVIEW_SIDE
                {
                    return None;
                }
                *texture = Some(ui.ctx().load_texture(
                    format!("pending-picture-{}", staged.id),
                    egui::ColorImage::from_rgba_unmultiplied([*width, *height], rgba),
                    egui::TextureOptions::LINEAR,
                ));
            }
            let handle = texture.as_ref().expect("prepared above");
            Some(egui::Image::from_texture(handle))
        }
        Pending::File(path) if Pending::is_picture_file(path) => {
            Some(widgets::file_image(ui, path))
        }
        _ => None,
    }
}

/// Bottom file strip and Send. The composer consumes the click through its normal send path.
pub fn bar(app: &mut App, ui: &mut egui::Ui) -> bool {
    let palette = app.palette;
    let selection_key = selection_key(app);
    let selected = selected(app, ui.ctx());
    let locale = app.locale;
    let busy = app.pending_picture_applying();
    let view_once = app.pending_supports_view_once() || app.pending_view_once;
    let mut send = false;
    let mut remove = None;
    let mut add = false;
    egui::Panel::bottom("attachment-review-strip")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(TILE + 12.0)
        .frame(
            Frame::new()
                .fill(palette.surface)
                // In line with the caption field above it.
                .inner_margin(Margin {
                    left: 8,
                    right: 8,
                    top: 2,
                    bottom: 10,
                }),
        )
        .show(ui, |ui| {
            // Rows as tall as a tile: a shorter centred row pushes tiles down
            // and off the bottom of the panel.
            let row = vec2(ui.available_width(), TILE);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let width = (ui.available_width() - if view_once { 92.0 } else { 56.0 }).max(0.0);
                ui.allocate_ui_with_layout(
                    vec2(width, TILE),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("pending-files")
                            .max_height(TILE)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                    let group = (app.pending.len() + 1) as f32
                                        * (TILE + ui.spacing().item_spacing.x);
                                    ui.add_space(((width - group) / 2.0).max(0.0));
                                    for (index, item) in app.pending.iter_mut().enumerate() {
                                        let (clicked, removed) = tile(
                                            ui,
                                            &palette,
                                            item,
                                            index,
                                            index == selected,
                                            locale,
                                        );
                                        if removed {
                                            remove = Some(index);
                                        } else if clicked {
                                            ui.ctx().data_mut(|data| {
                                                data.insert_temp(selection_key, item.id)
                                            });
                                        }
                                    }
                                    let button = add_tile(ui, &palette);
                                    button.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            crate::i18n::gettext(locale, "Add attachments"),
                                        )
                                    });
                                    add = button
                                        .on_hover_text(crate::i18n::gettext(
                                            locale,
                                            "Add attachments",
                                        ))
                                        .clicked();
                                });
                            });
                    },
                );
                if view_once
                    && super::conversation::view_once_button(app, ui)
                        .tab_stop(Stop::ViewOnce)
                        .clicked()
                {
                    app.actions
                        .push(Action::SetPendingViewOnce(!app.pending_view_once));
                }
                if busy {
                    ui.add_sized(vec2(44.0, 44.0), egui::Spinner::new())
                        .on_hover_text(crate::i18n::gettext(locale, "Applying picture edits…"));
                } else {
                    send = ui
                        .add_enabled_ui(video_ready(app, ui.ctx()), |ui| {
                            theme::circle_button(
                                ui,
                                Icon::Send,
                                44.0,
                                palette.accent,
                                palette.accent_hover,
                                palette.on_accent,
                                crate::i18n::gettext(locale, "Send").as_ref(),
                            )
                            .tab_stop(Stop::Send)
                            .clicked()
                        })
                        .inner;
                }
            });
        });
    if let Some(index) = remove {
        app.actions.push(Action::RemovePending(index));
    }
    if add {
        app.actions.push(Action::Attach { documents: false });
    }
    send
}

/// The tile after the files, the same size, that adds another.
fn add_tile(ui: &mut egui::Ui, palette: &theme::Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click());
    let response = response.tab_stop(Stop::ReviewAdd);
    theme::reveal_focus(&response);
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        ui.painter().rect(
            rect,
            6.0,
            if hovered {
                palette.surface_hover
            } else {
                egui::Color32::TRANSPARENT
            },
            Stroke::new(1.0, palette.secondary.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        theme::paint_icon(
            ui,
            Icon::Plus,
            Rect::from_center_size(rect.center(), Vec2::splat(22.0)),
            22.0,
            if hovered {
                palette.text
            } else {
                palette.secondary
            },
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A visible tile selects its file; its corner button removes only that file.
fn tile(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    item: &mut Staged,
    index: usize,
    selected: bool,
    locale: crate::i18n::Locale,
) -> (bool, bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click());
    let response = response.tab_stop(Stop::ReviewFile(index));
    theme::reveal_focus(&response);
    let name = file_name(&item.item);
    let label = if name.is_empty() {
        crate::i18n::gettext(locale, "Photo {}").replace("{}", &(index + 1).to_string())
    } else {
        format!(
            "{}: {name}",
            crate::i18n::gettext(locale, "Attachment {}").replace("{}", &(index + 1).to_string())
        )
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    ui.painter().rect_filled(rect, 6.0, palette.surface_hover);
    if let Some(image) = image(ui, item) {
        image
            .fit_to_exact_size(rect.size() - Vec2::splat(8.0))
            .corner_radius(4.0)
            .paint_at(ui, rect.shrink(4.0));
    } else if let Some(path) = item.item.video_path() {
        let info = selected.then(|| file_info(ui.ctx(), item.id, path, true));
        let texture = info
            .as_ref()
            .and_then(|info| info.get())
            .and_then(|info| info.video.as_ref())
            .and_then(|video| video.texture.as_ref());
        if let Some(texture) = texture {
            let size = texture.resolution_vec2();
            let fitted = size * ((TILE - 8.0) / size.x.max(size.y));
            egui::Image::from_texture(texture)
                .paint_at(ui, Rect::from_center_size(rect.center(), fitted));
        } else {
            theme::paint_icon(ui, Icon::Video, rect, 24.0, palette.secondary);
        }
    } else {
        theme::paint_icon(ui, Icon::FileText, rect, 24.0, palette.secondary);
    }
    if selected {
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let mut removed = false;
    if response.hovered() || response.has_focus() || selected {
        let close = Rect::from_min_size(rect.right_top() + vec2(-20.0, 0.0), Vec2::splat(20.0));
        let close_response = ui
            .interact(
                close,
                ui.scope_id().with(("unstage", item.id)),
                Sense::click(),
            )
            .tab_stop(Stop::ReviewRemove(index));
        close_response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                crate::i18n::gettext(locale, "Remove attachment"),
            )
        });
        ui.painter()
            .circle_filled(close.center(), 10.0, palette.overlay);
        theme::paint_icon(ui, Icon::X, close, 12.0, palette.text);
        removed = close_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }
    let clicked = response.clicked();
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    (clicked, removed)
}

/// Large selected file, below the chat header and above its existing caption field.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let selected = selected(app, ui.ctx());
    let can_send = !app.pending_picture_applying();
    let Some(item) = app.pending.get_mut(selected) else {
        return;
    };
    let target = item.id;
    let can_edit = editable(&item.item);
    let name = file_name(&item.item);
    let mut actions = Vec::new();
    let stage = ui.available_rect_before_wrap();
    ui.ctx().data_mut(|data| {
        data.insert_temp(egui::Id::unique("attachment-editor-stage"), (target, stage))
    });
    ui.painter()
        .rect_filled(ui.available_rect_before_wrap(), 0.0, palette.surface);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        if theme::icon_button(
            ui,
            Icon::X,
            20.0,
            palette.secondary,
            palette.text,
            &crate::i18n::gettext(app.locale, "Discard attachments"),
        )
        .tab_stop(Stop::ReviewClose)
        .clicked()
        {
            actions.push(Action::ClearPending);
        }
        if can_edit {
            if ui
                .add_enabled_ui(can_send, |ui| {
                    theme::soft_button(
                        ui,
                        &palette,
                        Some(Icon::Pencil),
                        &crate::i18n::gettext(app.locale, "Edit picture"),
                        false,
                    )
                    .tab_stop(Stop::ReviewEdit)
                })
                .inner
                .clicked()
            {
                actions.push(Action::EditPicture(target));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                for (icon, label, stop, action) in [
                    (
                        Icon::Download,
                        "Save picture as…",
                        Stop::ReviewSave,
                        Action::SavePendingPicture(target),
                    ),
                    (
                        Icon::Copy,
                        "Copy picture",
                        Stop::ReviewCopy,
                        Action::CopyPendingPicture(target),
                    ),
                ] {
                    if ui
                        .add_enabled_ui(can_send, |ui| {
                            theme::icon_button(
                                ui,
                                icon,
                                19.0,
                                palette.secondary,
                                palette.text,
                                &crate::i18n::gettext(app.locale, label),
                            )
                            .tab_stop(stop)
                        })
                        .inner
                        .clicked()
                    {
                        actions.push(action);
                    }
                }
            });
        }
    });
    let rect = ui.available_rect_before_wrap().shrink(20.0);
    if rect.is_positive() {
        if let Some(path) = item.item.video_path() {
            let document = as_document(&item.item, path);
            let info = file_info(ui.ctx(), target, path, true);
            show_video(app, ui, rect, target, &name, document, &info);
        } else if let Some(image) = image(ui, item) {
            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                image.load_for_size(ui.ctx(), rect.size())
            {
                let scale = (rect.width() / texture.size.x).min(rect.height() / texture.size.y);
                image.paint_at(
                    ui,
                    Rect::from_center_size(rect.center(), texture.size * scale),
                );
            } else {
                image.max_size(rect.size()).paint_at(ui, rect);
            }
        } else if matches!(item.item, Pending::Picture { .. }) {
            theme::paint_spinner(ui, rect, 24.0, palette.secondary);
        } else {
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Center)),
            );
            body.add_space((rect.height() / 2.0 - 65.0).max(0.0));
            let (icon, _) = body.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
            theme::paint_icon(&body, Icon::FileText, icon, 54.0, palette.secondary);
            body.add(egui::Label::new(egui::RichText::new(name).color(palette.text)).wrap());
            let size = match &item.item {
                Pending::Picture { .. } => None,
                Pending::File(path) | Pending::Document(path) => {
                    file_info(ui.ctx(), target, path, false)
                        .get()
                        .and_then(|info| info.size)
                }
            };
            if let Some(size) = size {
                body.label(egui::RichText::new(crate::util::bytes(size)).color(palette.secondary));
            }
        }
    }
    app.actions.extend(actions);
}

struct FileInfo {
    size: Option<u64>,
    video: Option<VideoPreview>,
}

struct VideoPreview {
    texture: Option<egui::TextureHandle>,
    playable: bool,
    seconds: u32,
    inline: bool,
}

/// Inspect only the selected file off the UI thread. Reselecting the same
/// path in a later draft gets a new identity, even if the file was replaced.
fn file_info(ctx: &egui::Context, id: u64, path: &Path, video: bool) -> Arc<OnceLock<FileInfo>> {
    let key = egui::Id::unique("attachment-review-file-info");
    let current = ctx.data(|data| data.get_temp::<(u64, Arc<OnceLock<FileInfo>>)>(key));
    if let Some((_, info)) = current.filter(|(target, _)| *target == id) {
        return info;
    }
    let info = Arc::new(OnceLock::new());
    ctx.data_mut(|data| data.insert_temp(key, (id, info.clone())));
    let result = Arc::downgrade(&info);
    let path = path.to_owned();
    let ctx = ctx.clone();
    if std::thread::Builder::new()
        .name("attachment-info".into())
        .spawn(move || {
            let size = std::fs::metadata(&path).ok().map(|info| info.len());
            let poster = if video {
                std::panic::catch_unwind(|| crate::animation::file_poster(&path))
                    .ok()
                    .flatten()
            } else {
                None
            };
            let Some(result) = result.upgrade() else {
                return;
            };
            let video = poster.map(|poster| {
                let playable = poster.picture.is_some();
                let pixels = poster
                    .picture
                    .map(|rgb| {
                        egui::ColorImage::from_rgb(
                            [rgb.width() as usize, rgb.height() as usize],
                            rgb.as_raw(),
                        )
                    })
                    .or_else(|| crate::animation::fallback_poster(&path));
                VideoPreview {
                    seconds: poster.seconds,
                    inline: poster.inline,
                    playable,
                    texture: pixels.map(|pixels| {
                        ctx.load_texture("attachment-poster", pixels, egui::TextureOptions::LINEAR)
                    }),
                }
            });
            let _ = result.set(FileInfo { size, video });
            ctx.request_repaint();
        })
        .is_err()
    {
        let _ = info.set(FileInfo {
            size: None,
            video: None,
        });
    }
    info
}

fn show_video(
    app: &mut App,
    ui: &mut egui::Ui,
    rect: Rect,
    target: u64,
    name: &str,
    document: bool,
    info: &OnceLock<FileInfo>,
) {
    use crate::i18n::gettext;
    let palette = app.palette;
    let Some(info) = info.get() else {
        theme::paint_spinner(ui, rect, 24.0, palette.secondary);
        return;
    };
    let video = info.video.as_ref();
    let mut details = Vec::new();
    if let Some(video) = video {
        details.push(crate::util::duration(video.seconds));
    }
    if let Some(size) = info.size {
        details.push(crate::util::bytes(size));
    }
    if document || video.is_some_and(|v| !v.inline) {
        details.push(gettext(app.locale, "Will be sent as a document").into_owned());
    } else if video.is_none() {
        details.push(
            gettext(
                app.locale,
                "Cannot read this MP4. Check the file or attach it as a document.",
            )
            .into_owned(),
        );
    }
    let footer = rect.with_min_y((rect.bottom() - 48.0).max(rect.top()));
    let mut labels = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(footer)
            .layout(Layout::top_down(Align::Center)),
    );
    labels.add(egui::Label::new(egui::RichText::new(name).color(palette.text)).truncate());
    labels.add(
        egui::Label::new(egui::RichText::new(details.join(" · ")).color(palette.secondary)).wrap(),
    );
    let stage = rect.with_max_y(footer.top() - 8.0);
    if !stage.is_positive() {
        return;
    }
    let Some(poster) = video.and_then(|v| v.texture.as_ref()) else {
        ui.painter().text(
            stage.center(),
            egui::Align2::CENTER_CENTER,
            gettext(app.locale, "Preview unavailable"),
            egui::FontId::proportional(16.0),
            palette.secondary,
        );
        return;
    };
    let id = format!("attachment:{target}");
    app.video.saw(&id);
    let status = app.video.status(&id);
    let texture = status
        .as_ref()
        .and_then(|s| s.frame.as_ref())
        .unwrap_or(poster);
    let size = texture.resolution_vec2();
    let scale = (stage.width() / size.x).min(stage.height() / size.y);
    let picture = Rect::from_center_size(stage.center(), size * scale);
    egui::Image::from_texture(texture)
        .corner_radius(6.0)
        .paint_at(ui, picture);
    if !video.is_some_and(|video| video.playable) {
        return;
    }
    let playing = status.is_some() && app.video.is_active();
    let (icon, label) = if playing {
        (Icon::Pause, gettext(app.locale, "Pause video preview"))
    } else {
        (Icon::Play, gettext(app.locale, "Play video preview"))
    };
    let response = ui
        .interact(
            picture,
            ui.scope_id().with(("play-preview", target)),
            Sense::click(),
        )
        .tab_stop(Stop::ReviewVideo);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.as_ref()));
    theme::reveal_focus(&response);
    if !playing || response.hovered() || response.has_focus() {
        ui.painter()
            .circle_filled(picture.center(), 25.0, egui::Color32::from_black_alpha(160));
        theme::paint_icon(ui, icon, picture, 24.0, egui::Color32::WHITE);
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        app.actions.push(Action::PreviewAttachmentVideo(target));
    }
}
