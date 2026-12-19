//! Edits a staged photo before it is sent.

use std::sync::Arc;

use egui::{Align, Color32, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};

use super::widgets;
use crate::app::{App, Pending};
use crate::i18n::gettext;
use crate::model::{
    Action, CropEdge, PictureCrop, PictureEdit, PictureMark, PictureSource, picture_mark_width,
};
use crate::theme::{self, Icon, Palette};

const HANDLE: f32 = 13.0;
const GRIP: f32 = 22.0;
const BORDER: f32 = 2.0;
const KEEP: f32 = 34.0;

const COLORS: [([u8; 3], &str); 4] = [
    ([239, 72, 75], "Red"),
    ([250, 202, 76], "Yellow"),
    ([55, 144, 255], "Blue"),
    ([255, 255, 255], "White"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Crop,
    Pen,
    Box,
}

#[derive(Clone, Default)]
struct History {
    undo: Vec<PictureEdit>,
    redo: Vec<PictureEdit>,
    crop_start: Option<PictureEdit>,
    mark: Option<PictureMark>,
    tool: Tool,
    color: usize,
}

impl History {
    fn record(&mut self, previous: PictureEdit) {
        if self.undo.len() == 32 {
            self.undo.remove(0);
        }
        self.undo.push(previous);
        self.redo.clear();
    }
}

pub(crate) fn area_id() -> egui::Id {
    egui::Id::unique("picture-editor")
}

pub(crate) fn keep_note_id() -> egui::Id {
    egui::Id::unique("picture-editor-keep")
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut edit) = app.picture_edit.clone() else {
        return;
    };
    let palette = app.palette;
    let locale = app.locale;
    let pasted = pasted_texture(app, ctx, &edit);
    let viewport = ctx.content_rect();
    let screen = app
        .staged_at(edit.target)
        .and_then(|_| super::attachment_preview::editor_rect(ctx, edit.target))
        .map(|rect| rect.intersect(viewport))
        .filter(|rect| rect.height() >= 180.0 && rect.width() >= 210.0)
        .unwrap_or(viewport);
    let history_id = area_id().with(edit.target);
    let mut history = ctx
        .data_mut(|data| data.remove_temp::<History>(history_id))
        .unwrap_or_default();
    let mut actions = Vec::new();
    ctx.memory_mut(|memory| {
        memory.set_modal_layer(egui::LayerId::new(egui::Order::Foreground, area_id()));
    });
    egui::Area::new(area_id())
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, palette.window);
            let room = rect.shrink2(vec2(12.0, 8.0));
            let top = Rect::from_min_size(room.min, vec2(room.width(), 40.0));
            let tools =
                Rect::from_min_size(pos2(room.left(), top.bottom()), vec2(room.width(), 42.0));
            ui.painter()
                .hline(tools.x_range(), tools.bottom(), (1.0, palette.outline));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(top)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    if button(ui, &palette, Icon::X, &gettext(locale, "Cancel (Esc)")) {
                        actions.push(Action::CancelPictureEdit);
                    }
                    if ui
                        .add_enabled_ui(!history.undo.is_empty(), |ui| {
                            theme::soft_button(ui, &palette, None, &gettext(locale, "Undo"), false)
                        })
                        .inner
                        .clicked()
                        && let Some(previous) = history.undo.pop()
                    {
                        history.redo.push(std::mem::replace(&mut edit, previous));
                    }
                    if ui
                        .add_enabled_ui(!history.redo.is_empty(), |ui| {
                            theme::soft_button(ui, &palette, None, &gettext(locale, "Redo"), false)
                        })
                        .inner
                        .clicked()
                        && let Some(next) = history.redo.pop()
                    {
                        history.undo.push(std::mem::replace(&mut edit, next));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let kept = theme::circle_button(
                            ui,
                            Icon::Check,
                            KEEP,
                            palette.accent,
                            palette.accent_hover,
                            palette.on_accent,
                            &gettext(
                                locale,
                                if history.tool == Tool::Crop {
                                    "Keep this crop"
                                } else {
                                    "Apply photo edits"
                                },
                            ),
                        );
                        ctx.data_mut(|data| data.insert_temp(keep_note_id(), kept.id));
                        if kept.clicked() {
                            actions.push(Action::ApplyPictureEdit);
                        }
                    });
                },
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(tools), |ui| {
                egui::ScrollArea::horizontal()
                    .id_salt("picture-tools")
                    .max_height(40.0)
                    .show(ui, |ui| {
                        ui.horizontal_centered(|ui| {
                            for (kind, symbol, label) in [
                                (Tool::Crop, Icon::Maximize, "Crop"),
                                (Tool::Pen, Icon::Pencil, "Draw"),
                                (Tool::Box, Icon::Rectangle, "Draw a rectangle"),
                            ] {
                                let tint = if history.tool == kind {
                                    palette.accent
                                } else {
                                    palette.secondary
                                };
                                let label = gettext(locale, label);
                                let tool = theme::icon_button(
                                    ui,
                                    symbol,
                                    19.0,
                                    tint,
                                    palette.text,
                                    &label,
                                );
                                tool.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::Button,
                                        true,
                                        history.tool == kind,
                                        &label,
                                    )
                                });
                                if tool.clicked() {
                                    history.tool = kind;
                                }
                            }
                            ui.separator();
                            if history.tool == Tool::Crop {
                                for (clockwise, symbol, label) in [
                                    (false, Icon::RotateLeft, "Turn left"),
                                    (true, Icon::RotateRight, "Turn right"),
                                ] {
                                    if button(ui, &palette, symbol, &gettext(locale, label)) {
                                        history.record(edit.clone());
                                        edit = edit.clone().turned(clockwise);
                                    }
                                }
                                if theme::soft_button(
                                    ui,
                                    &palette,
                                    None,
                                    &gettext(locale, "Reset"),
                                    false,
                                )
                                .clicked()
                                {
                                    history.record(edit.clone());
                                    edit = edit.clone().reset();
                                }
                            } else {
                                for (index, (rgb, label)) in COLORS.into_iter().enumerate() {
                                    let (rect, color) =
                                        ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                                    let label = gettext(locale, label);
                                    let selected = history.color == index;
                                    color.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            selected,
                                            &label,
                                        )
                                    });
                                    theme::focus_outline(ui, color.id, rect, 12.0);
                                    ui.painter().circle_filled(
                                        rect.center(),
                                        8.0,
                                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                                    );
                                    if selected {
                                        ui.painter().circle_stroke(
                                            rect.center(),
                                            11.0,
                                            (1.0, palette.text),
                                        );
                                    }
                                    if color.on_hover_text(label).clicked() {
                                        history.color = index;
                                    }
                                }
                            }
                        });
                    });
            });
            let inner = Rect::from_min_max(pos2(room.left(), tools.bottom() + 8.0), room.max);
            if inner.is_positive() {
                draw_picture(
                    ui,
                    &mut edit,
                    &mut history,
                    &palette,
                    pasted.as_ref(),
                    inner,
                );
            }
        });
    let closing =
        |action: &Action| matches!(action, Action::CancelPictureEdit | Action::ApplyPictureEdit);
    if !actions.iter().chain(app.actions.iter()).any(closing) {
        ctx.data_mut(|data| data.insert_temp(history_id, history));
    }
    app.picture_edit = Some(edit);
    app.actions.extend(actions);
}

fn button(ui: &mut egui::Ui, palette: &Palette, icon: Icon, label: &str) -> bool {
    theme::icon_button(ui, icon, 19.0, palette.secondary, palette.text, label).clicked()
}

fn draw_picture(
    ui: &mut egui::Ui,
    edit: &mut PictureEdit,
    history: &mut History,
    palette: &Palette,
    pasted: Option<&egui::TextureHandle>,
    inner: Rect,
) {
    let (wide, tall) = edit.displayed_size();
    let picture = fitted(vec2(wide as f32, tall as f32), inner);
    let scale = picture.width() / wide.max(1) as f32;
    if let Some(id) = texture(ui, &edit.source, pasted, picture.size()) {
        paint_turned(ui, id, picture, edit.turns);
    }
    match history.tool {
        Tool::Crop => crop_controls(ui, edit, history, picture, scale),
        Tool::Pen | Tool::Box => mark_controls(ui, edit, history, picture),
    }
    let width = (picture_mark_width(edit.width as f32, edit.height as f32) * scale).max(1.0);
    for mark in edit.marks.iter().chain(history.mark.iter()) {
        let [r, g, b] = mark.color;
        let color = Color32::from_rgb(r, g, b);
        let points = mark
            .points
            .iter()
            .map(|&source| {
                let [x, y] = turn_point(source, edit.turns);
                picture.min + vec2(x * picture.width(), y * picture.height())
            })
            .collect::<Vec<_>>();
        ui.painter()
            .with_clip_rect(picture)
            .add(egui::Shape::line(points, Stroke::new(width, color)));
    }
    let crop = to_screen(edit.crop, picture, scale);
    if history.tool == Tool::Crop || edit.crop != PictureCrop::full(wide, tall) {
        shade_outside(ui, *palette, picture, crop);
    }
}

fn crop_controls(
    ui: &egui::Ui,
    edit: &mut PictureEdit,
    history: &mut History,
    picture: Rect,
    scale: f32,
) {
    let crop = to_screen(edit.crop, picture, scale);
    let moving = ui.interact(crop, ui.scope_id().with("crop-inside"), Sense::DRAG);
    let responses = handles(crop).map(|(edge, at)| {
        let grip = Rect::from_center_size(at, Vec2::splat(GRIP));
        let response = ui
            .interact(
                grip,
                ui.scope_id().with(("crop-edge", edge as u8)),
                Sense::DRAG,
            )
            .on_hover_cursor(cursor(edge));
        (edge, response)
    });
    let (wide, tall) = edit.displayed_size();
    for (edge, response) in std::iter::once((CropEdge::Inside, moving)).chain(responses) {
        if response.drag_started() {
            history.crop_start = Some(edit.clone());
        }
        if response.dragged() {
            let delta = response.drag_delta() / scale;
            edit.crop = edit.crop.drag(
                edge,
                delta.x.round() as i64,
                delta.y.round() as i64,
                wide,
                tall,
            );
        }
        if response.drag_stopped()
            && let Some(previous) = history.crop_start.take()
            && previous.crop != edit.crop
        {
            history.record(previous);
        }
    }
}

fn mark_controls(ui: &egui::Ui, edit: &mut PictureEdit, history: &mut History, picture: Rect) {
    let response = ui
        .interact(picture, ui.scope_id().with("draw-picture"), Sense::DRAG)
        .on_hover_cursor(egui::CursorIcon::Crosshair);
    let normalized = |point: Pos2| {
        let local = (point - picture.min) / picture.size();
        turn_point(
            [local.x.clamp(0.0, 1.0), local.y.clamp(0.0, 1.0)],
            (4 - edit.turns) % 4,
        )
    };
    if response.drag_started()
        && let Some(start) = ui.input(|input| input.pointer.press_origin())
    {
        history.mark = Some(PictureMark {
            points: vec![normalized(start)],
            color: COLORS[history.color].0,
        });
    }
    if (response.dragged() || response.drag_stopped())
        && let Some(mark) = &mut history.mark
        && let Some(point) = response.interact_pointer_pos()
    {
        let current = normalized(point);
        if history.tool == Tool::Box {
            let [x, y] = mark.points[0];
            let [right, bottom] = current;
            mark.points.truncate(1);
            mark.points
                .extend([[right, y], [right, bottom], [x, bottom], [x, y]]);
        } else if mark.points.len() < 4096 && mark.points.last() != Some(&current) {
            mark.points.push(current);
        }
    }
    if response.drag_stopped()
        && let Some(mark) = history.mark.take()
        && mark.points.len() > 1
    {
        history.record(edit.clone());
        Arc::make_mut(&mut edit.marks).push(mark);
    }
}

fn turn_point([x, y]: [f32; 2], turns: u8) -> [f32; 2] {
    match turns % 4 {
        1 => [1.0 - y, x],
        2 => [1.0 - x, 1.0 - y],
        3 => [y, 1.0 - x],
        _ => [x, y],
    }
}
/// The largest rectangle of `shape`'s proportions centred in `room`.
fn fitted(shape: Vec2, room: Rect) -> Rect {
    let scale = (room.width() / shape.x.max(1.0)).min(room.height() / shape.y.max(1.0));
    Rect::from_center_size(room.center(), shape * scale)
}

/// The texture to draw a pasted picture with, built from its buffer when the
/// strip no longer has it. Cropping a pasted picture leaves a file on disk and
/// takes the strip's copy of the pixels with it, so on the second visit the
/// pixels have to come from the buffer the crop was taken from.
fn pasted_texture(
    app: &mut App,
    ctx: &egui::Context,
    edit: &crate::model::PictureEdit,
) -> Option<egui::TextureHandle> {
    if let Some(at) = app.staged_at(edit.target)
        && let Some(Pending::Picture {
            texture: Some(handle),
            ..
        }) = app.pending.get(at).map(|staged| &staged.item)
    {
        return Some(handle.clone());
    }
    let PictureSource::Pasted(rgba) = &edit.source else {
        return None;
    };
    let key = std::sync::Arc::as_ptr(rgba) as usize;
    if let Some((cached, handle)) = &app.picture_texture
        && *cached == key
    {
        return Some(handle.clone());
    }
    let image = pasted_image(rgba, edit.width, edit.height)?;
    let handle = ctx.load_texture(
        format!("edited-picture-{key}"),
        image,
        egui::TextureOptions::LINEAR,
    );
    app.picture_texture = Some((key, handle.clone()));
    Some(handle)
}

/// A pasted buffer as an image to upload, capped the way the strip caps its own
/// copy so a large paste does not meet the GPU's texture limit here.
fn pasted_image(rgba: &[u8], width: u32, height: u32) -> Option<egui::ColorImage> {
    let full = image::RgbaImage::from_raw(width.max(1), height.max(1), rgba.to_vec())?;
    let small = if width > 1024 || height > 1024 {
        let scale = 1024.0 / width.max(height) as f32;
        let (wide, tall) = (
            ((width as f32 * scale) as u32).max(1),
            ((height as f32 * scale) as u32).max(1),
        );
        image::imageops::resize(&full, wide, tall, image::imageops::FilterType::Triangle)
    } else {
        full
    };
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [small.width() as usize, small.height() as usize],
        &small,
    ))
}

/// The picture's texture, once it is ready to draw.
fn texture(
    ui: &mut egui::Ui,
    source: &PictureSource,
    pasted: Option<&egui::TextureHandle>,
    size: Vec2,
) -> Option<egui::TextureId> {
    match source {
        PictureSource::File(path) => {
            let image = widgets::file_image(ui, path);
            match image.load_for_size(ui.ctx(), size) {
                Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.id),
                _ => None,
            }
        }
        PictureSource::Pasted(_) => pasted.map(egui::TextureHandle::id),
    }
}

/// Which corner of the texture each corner of the picture takes, turned by
/// whole quarter turns clockwise. Read as the picture's own corners, going
/// clockwise from the top left.
fn turned_corners(turns: u8) -> [Pos2; 4] {
    let quarter = usize::from(turns % 4);
    let corners = [
        Pos2::new(0.0, 0.0),
        Pos2::new(1.0, 0.0),
        Pos2::new(1.0, 1.0),
        Pos2::new(0.0, 1.0),
    ];
    [
        corners[(4 - quarter) % 4],
        corners[(5 - quarter) % 4],
        corners[(6 - quarter) % 4],
        corners[(7 - quarter) % 4],
    ]
}

/// Draws the picture into `rect`, turned by whole quarter turns clockwise.
/// The turn is taken out of the texture's own corners, so the pixels are
/// never copied and turning a picture costs nothing.
fn paint_turned(ui: &egui::Ui, texture: egui::TextureId, rect: Rect, turns: u8) {
    let places = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let mut mesh = egui::epaint::Mesh {
        texture_id: texture,
        ..Default::default()
    };
    for (place, uv) in places.into_iter().zip(turned_corners(turns)) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: place,
            uv,
            color: Color32::WHITE,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Where a crop's edges and corners are on screen.
fn handles(crop: Rect) -> [(CropEdge, Pos2); 8] {
    [
        (CropEdge::TopLeft, crop.left_top()),
        (CropEdge::Top, crop.center_top()),
        (CropEdge::TopRight, crop.right_top()),
        (CropEdge::Right, crop.right_center()),
        (CropEdge::BottomRight, crop.right_bottom()),
        (CropEdge::Bottom, crop.center_bottom()),
        (CropEdge::BottomLeft, crop.left_bottom()),
        (CropEdge::Left, crop.left_center()),
    ]
}

/// The crop's place on screen, given where the picture is drawn.
fn to_screen(crop: PictureCrop, picture: Rect, scale: f32) -> Rect {
    Rect::from_min_size(
        picture.min + vec2(crop.x as f32 * scale, crop.y as f32 * scale),
        vec2(crop.width as f32 * scale, crop.height as f32 * scale),
    )
}

/// The cursor that fits the edge being dragged.
fn cursor(edge: CropEdge) -> egui::CursorIcon {
    match edge {
        CropEdge::Left | CropEdge::Right => egui::CursorIcon::ResizeHorizontal,
        CropEdge::Top | CropEdge::Bottom => egui::CursorIcon::ResizeVertical,
        CropEdge::TopLeft | CropEdge::BottomRight => egui::CursorIcon::ResizeNwSe,
        CropEdge::TopRight | CropEdge::BottomLeft => egui::CursorIcon::ResizeNeSw,
        CropEdge::Inside => egui::CursorIcon::Grab,
    }
}

/// Fades what the crop leaves out toward the window, and marks the crop's
/// border and handles in the theme's accent.
fn shade_outside(ui: &egui::Ui, palette: theme::Palette, picture: Rect, crop: Rect) {
    let shade = palette.window.gamma_multiply(0.7);
    for outside in [
        Rect::from_min_max(picture.min, pos2(picture.max.x, crop.min.y)),
        Rect::from_min_max(pos2(picture.min.x, crop.max.y), picture.max),
        Rect::from_min_max(
            pos2(picture.min.x, crop.min.y),
            pos2(crop.min.x, crop.max.y),
        ),
        Rect::from_min_max(
            pos2(crop.max.x, crop.min.y),
            pos2(picture.max.x, crop.max.y),
        ),
    ] {
        if outside.is_positive() {
            ui.painter().rect_filled(outside, 0.0, shade);
        }
    }
    ui.painter().rect_stroke(
        crop,
        0.0,
        Stroke::new(BORDER, palette.accent),
        StrokeKind::Inside,
    );
    for (_, at) in handles(crop) {
        let handle = Rect::from_center_size(at, Vec2::splat(HANDLE));
        ui.painter().rect_filled(handle, 2.0, palette.accent);
        ui.painter().rect_stroke(
            handle,
            2.0,
            Stroke::new(1.0, palette.on_accent),
            StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_fills_the_room_in_one_direction() {
        let room = Rect::from_min_size(egui::pos2(10.0, 10.0), vec2(1000.0, 500.0));
        let wide = fitted(vec2(1920.0, 1080.0), room);
        assert!((wide.height() - 500.0).abs() < 0.01);
        assert!((wide.width() - 500.0 * 16.0 / 9.0).abs() < 0.01);
        assert_eq!(wide.center(), room.center());
        let tall = fitted(vec2(100.0, 1000.0), room);
        assert!((tall.height() - 500.0).abs() < 0.01 && tall.width() < 60.0);
    }

    #[test]
    fn a_quarter_turn_clockwise_puts_the_top_left_at_the_top_right() {
        assert_eq!(
            turned_corners(1),
            [
                Pos2::new(0.0, 1.0),
                Pos2::new(0.0, 0.0),
                Pos2::new(1.0, 0.0),
                Pos2::new(1.0, 1.0),
            ]
        );
    }

    #[test]
    fn turning_takes_whole_quarters_and_comes_back_round() {
        assert_eq!(
            turned_corners(0),
            [
                Pos2::new(0.0, 0.0),
                Pos2::new(1.0, 0.0),
                Pos2::new(1.0, 1.0),
                Pos2::new(0.0, 1.0),
            ]
        );
        assert_eq!(turned_corners(4), turned_corners(0));
        assert_eq!(turned_corners(7), turned_corners(3));
        // Half a turn puts each corner where the one across from it was.
        assert_eq!(turned_corners(2)[0], Pos2::new(1.0, 1.0));
        assert_eq!(turned_corners(2)[1], Pos2::new(0.0, 1.0));
    }
}
