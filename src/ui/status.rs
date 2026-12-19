use std::path::Path;

use egui::{Align, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2, vec2};

use crate::app::App;
use crate::i18n::gettext;
use crate::model::{
    Action, Content, Dialog, Media, MediaState, StatusAudience, StatusPost, StatusReply,
};
use crate::theme::{self, Icon, Palette};

use super::focus::{Stop, TabStop};
use super::widgets;

const COMPOSE: [(bool, Icon, &str); 2] = [
    (false, Icon::Pencil, "Text status"),
    (true, Icon::Image, "Photo or video"),
];

pub(super) fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.status_composer.is_some() {
        if app.status_privacy_open {
            composer_privacy(app, ui);
        } else {
            compose(app, ui);
        }
        return;
    }
    let selected = app
        .selected_status
        .as_ref()
        .and_then(|key| app.statuses.iter().find(|post| &post.key == key).cloned());
    if let Some(post) = selected {
        viewer(app, ui, &post);
        return;
    }
    if ui.available_width() < 650.0 {
        sidebar(app, ui);
        return;
    }

    let palette = app.palette;
    let panel = egui::Panel::left("status-list")
        .default_size(app.settings.sidebar_width.clamp(270.0, 370.0))
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.sidebar()));
    let list = panel.show(ui, |ui| sidebar(app, ui));
    widgets::paint_edge_beside(ui, &palette, list.response.rect);
    create_panel(app, ui);
}

fn sidebar(app: &mut App, ui: &mut egui::Ui) {
    header(app, ui);
    ui.separator();
    if app.status_privacy_open {
        privacy(app, ui);
    } else {
        list(app, ui);
    }
}

fn header(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let palette = app.palette;
    Frame::new()
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 28.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    if app.status_privacy_open {
                        if theme::icon_button(
                            ui,
                            Icon::ArrowLeft,
                            18.0,
                            palette.secondary,
                            palette.text,
                            gettext(locale, "Back to status updates").as_ref(),
                        )
                        .tab_stop(Stop::Back)
                        .clicked()
                        {
                            app.actions.push(Action::ShowStatusPrivacy(false));
                        }
                        theme::text(
                            ui,
                            gettext(locale, "Status privacy"),
                            theme::semibold(18.0),
                            palette.text,
                        );
                        return;
                    }
                    theme::text(
                        ui,
                        gettext(locale, "Status"),
                        theme::bold(20.0),
                        palette.text,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = theme::icon_button(
                            ui,
                            Icon::Plus,
                            18.0,
                            palette.secondary,
                            palette.text,
                            gettext(locale, "New status").as_ref(),
                        )
                        .tab_stop(Stop::NewChat);
                        add_menu(app, ui, &add);
                        let menu = theme::icon_button(
                            ui,
                            Icon::Ellipsis,
                            18.0,
                            palette.secondary,
                            palette.text,
                            gettext(locale, "Status options").as_ref(),
                        );
                        let privacy = gettext(locale, "Status privacy");
                        let width =
                            widgets::menu_width(ui, &[privacy.as_ref()], true).clamp(132.0, 220.0);
                        egui::Popup::menu(&menu)
                            .id(egui::Id::unique("status-options-popup"))
                            .width(width)
                            .frame(widgets::menu_frame(&palette))
                            .show(|ui| {
                                if widgets::menu_item(ui, &palette, Some(Icon::Lock), &privacy) {
                                    app.actions.push(Action::ShowStatusPrivacy(true));
                                    ui.close();
                                }
                            });
                    });
                },
            );
        });
}

fn add_menu(app: &mut App, ui: &egui::Ui, response: &egui::Response) {
    let palette = app.palette;
    let labels = COMPOSE.map(|(_, _, title)| gettext(app.locale, title));
    let width = widgets::menu_width(ui, &labels.each_ref().map(|label| label.as_ref()), true)
        .clamp(146.0, 240.0);
    egui::Popup::menu(response)
        .width(width)
        .frame(widgets::menu_frame(&palette))
        .show(|ui| {
            for ((media, icon, _), label) in COMPOSE.into_iter().zip(labels) {
                if widgets::menu_item(ui, &palette, Some(icon), &label) {
                    app.actions.push(Action::ComposeStatus { media });
                    ui.close();
                }
            }
        });
}

fn create_panel(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    ui.add_space((ui.available_height() * 0.42 - 90.0).max(14.0));
    ui.vertical_centered(|ui| {
        theme::icon(ui, Icon::StatusUpdates, 45.0, palette.accent);
        ui.add_space(9.0);
        theme::text(
            ui,
            gettext(app.locale, "Create a status"),
            theme::bold(25.0),
            palette.text,
        );
        theme::text(
            ui,
            gettext(app.locale, "Share text, photos, or video for 24 hours."),
            theme::regular(14.0),
            palette.secondary,
        );
        ui.add_space(12.0);
        let width = COMPOSE
            .iter()
            .map(|(_, _, title)| {
                theme::soft_button_width(ui, gettext(app.locale, title).as_ref(), true)
            })
            .sum::<f32>()
            + ui.spacing().item_spacing.x * (COMPOSE.len() - 1) as f32;
        ui.allocate_ui_with_layout(
            vec2(width.min(ui.available_width()), 0.0),
            Layout::left_to_right(Align::Center).with_main_wrap(true),
            |ui| {
                for (media, icon, title) in COMPOSE {
                    if theme::soft_button(
                        ui,
                        &palette,
                        Some(icon),
                        gettext(app.locale, title).as_ref(),
                        !media,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::ComposeStatus { media });
                    }
                }
            },
        );
    });
}

pub(super) fn viewer_background(app: &App) -> Option<egui::Color32> {
    if let Some(draft) = &app.status_composer {
        return (!app.status_privacy_open && draft.media.is_none())
            .then(|| status_color(draft.background));
    }
    let key = app.selected_status.as_ref()?;
    let post = app.statuses.iter().find(|post| &post.key == key)?;
    Some(if matches!(post.content, Content::Text { .. }) {
        status_text_color(post)
    } else {
        egui::Color32::from_rgb(14, 21, 24)
    })
}

fn status_text_color(post: &StatusPost) -> egui::Color32 {
    status_color(post.color.unwrap_or(0xff176654))
}

fn status_color(argb: u32) -> egui::Color32 {
    let color = argb.to_be_bytes();
    egui::Color32::from_rgb(color[1], color[2], color[3])
}

pub(super) fn audience_label(
    locale: crate::i18n::Locale,
    audience: StatusAudience,
) -> std::borrow::Cow<'static, str> {
    match audience {
        StatusAudience::Contacts => gettext(locale, "My contacts"),
        StatusAudience::ExcludedContacts => gettext(locale, "My contacts except…"),
        StatusAudience::SelectedContacts => gettext(locale, "Only share with…"),
        StatusAudience::Other => gettext(locale, "Custom audience"),
    }
}

fn privacy(app: &mut App, ui: &mut egui::Ui) {
    egui::ScrollArea::vertical()
        .id_salt("status-privacy-scroll")
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(16, 14))
                .show(ui, |ui| privacy_controls(app, ui));
        });
}

pub(super) fn privacy_controls(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let palette = app.palette;
    heading(ui, app, "Who can see your status");
    ui.add_space(6.0);
    let snapshot = app.status_privacy.clone();
    let editable = snapshot
        .as_ref()
        .is_some_and(|privacy| privacy.audience != StatusAudience::Other)
        && app.is_connected()
        && !app.status_privacy_saving
        && !app.status_posting();
    for (audience, detail) in [
        (StatusAudience::Contacts, "All your WhatsApp contacts"),
        (
            StatusAudience::ExcludedContacts,
            "Exclude selected contacts",
        ),
        (StatusAudience::SelectedContacts, "Only selected contacts"),
    ] {
        let current = snapshot
            .as_ref()
            .filter(|privacy| privacy.audience == audience);
        let active = current.is_some();
        let description = match (current, audience) {
            (Some(privacy), StatusAudience::ExcludedContacts) => {
                gettext(locale, "Excluded contacts: {count}")
                    .replace("{count}", &privacy.members.len().to_string())
            }
            (Some(privacy), StatusAudience::SelectedContacts) => {
                gettext(locale, "Selected contacts: {count}")
                    .replace("{count}", &privacy.members.len().to_string())
            }
            _ => gettext(locale, detail).into_owned(),
        };
        if ui
            .add_enabled_ui(editable, |ui| {
                privacy_choice(
                    ui,
                    &palette,
                    &audience_label(locale, audience),
                    &description,
                    active,
                )
            })
            .inner
            .clicked()
        {
            match audience {
                StatusAudience::Contacts if !active => {
                    app.actions.push(Action::SaveStatusPrivacy(audience));
                }
                StatusAudience::ExcludedContacts | StatusAudience::SelectedContacts => {
                    app.actions
                        .push(Action::ShowDialog(Dialog::EditStatusPrivacy(audience)));
                }
                _ => {}
            }
        }
    }
    if app.status_privacy_saving && app.dialog.is_none() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(gettext(locale, "Saving status privacy…").as_ref());
        });
    }
    if snapshot.is_none() {
        ui.label(gettext(locale, "Status privacy has not synced from your phone yet.").as_ref());
    } else if snapshot
        .as_ref()
        .is_some_and(|privacy| privacy.audience == StatusAudience::Other)
    {
        ui.label(gettext(locale, "Edit your custom status audience on your phone.").as_ref());
    } else if !app.is_connected() {
        ui.label(gettext(locale, "Connect to WhatsApp to edit status privacy").as_ref());
    }
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(6.0);
    heading(ui, app, "Story sharing");
    for (name, enabled) in [
        (
            "Facebook Story",
            snapshot.as_ref().and_then(|privacy| privacy.facebook),
        ),
        (
            "Instagram Story",
            snapshot.as_ref().and_then(|privacy| privacy.instagram),
        ),
    ] {
        let value = gettext(
            locale,
            match enabled {
                Some(true) => "On",
                Some(false) => "Off",
                None => "Not synced",
            },
        );
        ui.horizontal(|ui| {
            ui.label(gettext(locale, name).as_ref());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(egui::RichText::new(value.as_ref()).color(palette.secondary));
            });
        });
    }
    ui.add_space(10.0);
    ui.label(
        egui::RichText::new(
            gettext(locale, "Manage story sharing in WhatsApp on your phone.").as_ref(),
        )
        .color(palette.secondary),
    );
}

fn privacy_choice(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    title: &str,
    detail: &str,
    active: bool,
) -> egui::Response {
    let width = ui.available_width();
    let text_width = (width - 52.0).max(1.0);
    let title_line = widgets::line(
        ui,
        title,
        theme::semibold(14.5),
        palette.text,
        text_width,
        2,
    );
    let detail_line = widgets::line(
        ui,
        detail,
        theme::regular(13.0),
        palette.secondary,
        text_width,
        3,
    );
    let text_height = title_line.size().y + 3.0 + detail_line.size().y;
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, (text_height + 18.0).max(58.0)), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::RadioButton,
            ui.is_enabled(),
            active,
            format!("{title}. {detail}"),
        )
    });
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, 9.0);
    if ui.is_rect_visible(rect) {
        if active || response.hovered() {
            widgets::dialog_row_highlight(
                ui,
                rect,
                if active {
                    palette.surface_hover
                } else {
                    palette.surface
                },
            );
        }
        let center = egui::pos2(rect.left() + 18.0, rect.center().y);
        let color = if active { palette.accent } else { palette.dim };
        ui.painter()
            .circle_stroke(center, 7.5, Stroke::new(1.5, color));
        if active {
            ui.painter().circle_filled(center, 4.0, color);
        }
        let x = rect.left() + 36.0;
        let y = rect.center().y - text_height / 2.0;
        title_line.paint(ui, egui::pos2(x, y), palette.text);
        detail_line.paint(
            ui,
            egui::pos2(x, y + title_line.size().y + 3.0),
            palette.secondary,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn edit_privacy(app: &mut App, ui: &mut egui::Ui, audience: StatusAudience) {
    let locale = app.locale;
    let palette = app.palette;
    let saving = app.status_privacy_saving;
    let changed = app.status_privacy.as_ref() != app.status_privacy_edit.as_ref();
    let editable = !saving && !changed && app.is_connected() && !app.status_posting();
    let height = ui.ctx().content_rect().height();
    ui.set_height((height * 0.86).min(710.0).min((height - 52.0).max(1.0)));

    ui.horizontal(|ui| {
        if theme::icon_button(
            ui,
            Icon::X,
            16.0,
            palette.secondary,
            palette.text,
            &gettext(locale, "Close"),
        )
        .clicked()
        {
            app.actions.push(Action::CloseDialog);
        }
        theme::text(
            ui,
            audience_label(locale, audience),
            theme::semibold(17.0),
            palette.text,
        );
    });
    let width = ui.available_width();
    let search = widgets::search_field(
        ui,
        locale,
        &palette,
        egui::Id::unique(super::STATUS_PRIVACY_SEARCH),
        &mut app.status_privacy_search,
        &gettext(locale, "Search name or number"),
        width,
    );
    if ui.memory(|memory| memory.focused().is_none()) {
        search.request_focus();
    }
    if changed {
        ui.label(
            gettext(
                locale,
                "Status privacy changed. Reopen the editor to try again.",
            )
            .as_ref(),
        );
    }
    let contacts = privacy_contacts(app);
    let picked: Vec<_> = contacts
        .iter()
        .filter(|(_, id)| app.status_privacy_members.contains(id))
        .map(|(_, id)| id.clone())
        .collect();
    if !picked.is_empty() {
        egui::ScrollArea::vertical()
            .id_salt("status-privacy-picked")
            .max_height((height * 0.15).clamp(36.0, 108.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    widgets::contact_chips(app, ui, &picked, |app, id| {
                        app.status_privacy_members.remove(id);
                    });
                });
            });
    }

    let needle = crate::util::search_key(app.status_privacy_search.trim());
    let contacts: Vec<_> = contacts
        .into_iter()
        .filter(|(name, id)| {
            crate::util::search_matches(&crate::util::search_key(name), &needle)
                || crate::model::phone_of(id).is_some_and(|phone| phone.contains(&needle))
        })
        .collect();
    let all_picked = contacts
        .iter()
        .all(|(_, id)| app.status_privacy_members.contains(id));
    ui.horizontal(|ui| {
        heading(ui, app, "Contacts");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let bulk = if all_picked {
                gettext(locale, "Deselect matching contacts")
            } else {
                gettext(locale, "Select matching contacts")
            };
            if ui
                .add_enabled_ui(editable && !contacts.is_empty(), |ui| {
                    theme::icon_button(
                        ui,
                        Icon::ListChecks,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &bulk,
                    )
                })
                .inner
                .clicked()
            {
                for (_, id) in &contacts {
                    if all_picked {
                        app.status_privacy_members.remove(id);
                    } else {
                        app.status_privacy_members.insert(id.clone());
                    }
                }
            }
        });
    });

    const ROW_HEIGHT: f32 = 50.0;
    let mut list = egui::ScrollArea::vertical()
        .id_salt("status-privacy-contacts")
        .max_height((ui.available_height() - 54.0).max(36.0))
        .auto_shrink([false, false]);
    if search.changed() {
        list = list.vertical_scroll_offset(0.0);
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if contacts.is_empty() {
            list.show(ui, |ui| {
                theme::text(
                    ui,
                    gettext(locale, "No matching contacts"),
                    theme::regular(13.0),
                    palette.secondary,
                );
            });
        } else {
            list.show_rows(ui, ROW_HEIGHT, contacts.len(), |ui, range| {
                ui.add_enabled_ui(editable, |ui| {
                    for (name, id) in &contacts[range] {
                        ui.push_id(id, |ui| privacy_contact_row(app, ui, id, name, ROW_HEIGHT));
                    }
                });
            });
        }
    });

    ui.separator();
    ui.horizontal(|ui| {
        let count = app.status_privacy_members.len().to_string();
        let selection_count = if audience == StatusAudience::ExcludedContacts {
            gettext(locale, "Excluded contacts: {count}")
        } else {
            gettext(locale, "Selected contacts: {count}")
        }
        .replace("{count}", &count);
        if saving {
            ui.spinner();
            ui.label(gettext(locale, "Saving status privacy…").as_ref());
        } else {
            ui.label(selection_count);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let can_save = editable
                && (audience != StatusAudience::SelectedContacts
                    || !app.status_privacy_members.is_empty());
            if ui
                .add_enabled_ui(can_save, |ui| {
                    theme::soft_button(
                        ui,
                        &palette,
                        Some(Icon::Check),
                        &gettext(locale, "Save"),
                        true,
                    )
                })
                .inner
                .clicked()
            {
                app.actions.push(Action::SaveStatusPrivacy(audience));
            }
        });
    });
}

fn privacy_contacts(app: &App) -> Vec<(String, String)> {
    let own = app.our_ids();
    let mut contacts: Vec<_> = app
        .contacts
        .iter()
        .filter(|(id, contact)| {
            crate::model::ChatKind::from_id(id) == crate::model::ChatKind::Direct
                && contact.full_name.as_deref().is_some_and(|name| {
                    let name = name.trim();
                    !name.is_empty()
                        && !(name.chars().any(char::is_numeric)
                            && name.chars().all(|ch| {
                                ch.is_numeric()
                                    || ch.is_whitespace()
                                    || matches!(
                                        ch,
                                        '+' | '-' | '(' | ')' | '.' | '…' | '·' | '•' | '*'
                                    )
                            }))
                })
        })
        .map(|(id, _)| id)
        .filter(|id| !own.contains(&id.as_str()) && !app.chat(id).is_some_and(|chat| chat.locked))
        .map(|id| (app.display_name(id), id.clone()))
        .collect();
    contacts.sort_by_cached_key(|(name, id)| (crate::util::search_key(name), id.clone()));
    contacts
}

fn privacy_contact_row(app: &mut App, ui: &mut egui::Ui, id: &str, name: &str, height: f32) {
    let palette = app.palette;
    let picked = app.status_privacy_members.contains(id);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), picked, name)
    });
    theme::reveal_focus(&response);
    theme::focus_outline(ui, response.id, rect, 8.0);
    if ui.is_rect_visible(rect) {
        if picked || response.hovered() {
            widgets::dialog_row_highlight(ui, rect, palette.surface);
        }
        let y = rect.center().y;
        let check =
            egui::Rect::from_center_size(egui::pos2(rect.left() + 17.0, y), Vec2::splat(16.0));
        if picked {
            ui.painter().rect_filled(check, 4.0, palette.accent);
            theme::paint_icon(ui, Icon::Check, check, 13.0, contrast(palette.accent));
        } else {
            ui.painter().rect_stroke(
                check,
                4.0,
                Stroke::new(1.5, palette.dim),
                egui::StrokeKind::Inside,
            );
        }
        let face =
            egui::Rect::from_center_size(egui::pos2(rect.left() + 50.0, y), Vec2::splat(36.0));
        let picture = app.avatar(id);
        widgets::paint_avatar(ui, &palette, face, name, id, picture.as_deref());
        let x = face.right() + 10.0;
        let width = (rect.right() - x - 8.0).max(1.0);
        let title = widgets::line(ui, name, theme::medium(14.0), palette.text, width, 1);
        let phone = crate::model::phone_of(id)
            .map(crate::util::phone)
            .filter(|phone| phone != name);
        if let Some(phone) = phone {
            let detail = widgets::line(
                ui,
                &phone,
                theme::regular(12.0),
                palette.secondary,
                width,
                1,
            );
            title.paint(ui, egui::pos2(x, y - title.size().y - 1.0), palette.text);
            detail.paint(ui, egui::pos2(x, y + 1.0), palette.secondary);
        } else {
            title.paint(ui, egui::pos2(x, y - title.size().y / 2.0), palette.text);
        }
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
        && !app.status_privacy_members.remove(id)
    {
        app.status_privacy_members.insert(id.to_owned());
    }
}

fn status_groups(posts: &[StatusPost]) -> Vec<Vec<&StatusPost>> {
    let mut senders = std::collections::BTreeMap::<&str, Vec<&StatusPost>>::new();
    for post in posts {
        let sender = if post.own { "" } else { &post.key.sender };
        senders.entry(sender).or_default().push(post);
    }
    let mut groups: Vec<_> = senders.into_values().collect();
    for group in &mut groups {
        group.sort_unstable_by(|a, b| {
            a.timestamp
                .cmp(&b.timestamp)
                .then_with(|| a.key.cmp(&b.key))
        });
    }
    groups.sort_unstable_by(|a, b| {
        let a = a.last().expect("status group is nonempty");
        let b = b.last().expect("status group is nonempty");
        b.timestamp
            .cmp(&a.timestamp)
            .then_with(|| a.key.cmp(&b.key))
    });
    groups
}

pub(super) fn contact_posts<'a>(
    posts: &'a [StatusPost],
    jid: &str,
    now: i64,
) -> Vec<&'a StatusPost> {
    let cutoff = now.saturating_sub(crate::model::STATUS_LIFETIME);
    let mut matching: Vec<_> = posts
        .iter()
        .filter(|post| !post.own && post.key.sender == jid && post.timestamp > cutoff)
        .collect();
    matching.sort_unstable_by(|a, b| {
        a.timestamp
            .cmp(&b.timestamp)
            .then_with(|| a.key.cmp(&b.key))
    });
    matching
}

fn status_start<'a>(group: &[&'a StatusPost]) -> Option<&'a StatusPost> {
    group
        .iter()
        .copied()
        .find(|post| !post.seen)
        .or_else(|| group.first().copied())
}

fn list(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let palette = app.palette;
    let posts = app.statuses.clone();
    let groups = status_groups(&posts);
    egui::ScrollArea::vertical()
        .id_salt("status-updates")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    let own = groups.iter().find(|group| group[0].own);
                    row(app, ui, own.map_or(&[], Vec::as_slice));
                    if groups.iter().all(|group| group[0].own) {
                        widgets::empty_state(
                            ui,
                            &palette,
                            Icon::StatusUpdates,
                            gettext(locale, "No recent status updates").as_ref(),
                            gettext(locale, "Updates received on this device appear here.")
                                .as_ref(),
                        );
                    }
                    for (seen, title) in [(false, "Recent updates"), (true, "Viewed updates")] {
                        let mut rows = groups
                            .iter()
                            .filter(|group| {
                                !group[0].own && group.iter().all(|post| post.seen) == seen
                            })
                            .peekable();
                        if rows.peek().is_some() {
                            ui.add_space(14.0);
                            heading(ui, app, title);
                            ui.add_space(4.0);
                            for group in rows {
                                row(app, ui, group);
                            }
                        }
                    }
                });
        });
}

fn heading(ui: &mut egui::Ui, app: &App, title: &'static str) {
    theme::text(
        ui,
        gettext(app.locale, title),
        theme::semibold(14.0),
        app.palette.secondary,
    );
}

fn composer_privacy(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    Frame::new()
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if theme::icon_button(
                    ui,
                    Icon::ArrowLeft,
                    20.0,
                    palette.secondary,
                    palette.text,
                    &gettext(app.locale, "Back to status editor"),
                )
                .tab_stop(Stop::Back)
                .clicked()
                {
                    app.actions.push(Action::ShowStatusPrivacy(false));
                }
                theme::text(
                    ui,
                    gettext(app.locale, "Status privacy"),
                    theme::bold(18.0),
                    palette.text,
                );
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("status-composer-audience")
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width().min(450.0), 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.add_space(12.0);
                                privacy_controls(app, ui);
                            },
                        );
                    });
                });
        });
}

fn compose(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let path = app
        .status_composer
        .as_ref()
        .and_then(|draft| draft.media.clone());
    let busy = app.status_posting() || app.status_media_request.is_some();
    let mut palette = app.palette;
    if let Some(background) = viewer_background(app) {
        palette.text = contrast(background);
        palette.secondary = theme::blend(background, palette.text, 0.74);
        palette.surface = theme::blend(background, palette.text, 0.14);
        palette.surface_hover = theme::blend(background, palette.text, 0.22);
    }

    Frame::new()
        .inner_margin(Margin::symmetric(18, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let close = gettext(locale, "Close status editor");
                if ui
                    .add_enabled_ui(!app.status_posting(), |ui| {
                        theme::icon_button(
                            ui,
                            Icon::X,
                            20.0,
                            palette.secondary,
                            palette.text,
                            &close,
                        )
                    })
                    .inner
                    .tab_stop(Stop::Back)
                    .clicked()
                {
                    app.actions.push(Action::CloseStatusComposer);
                }
                let title = gettext(
                    locale,
                    if path.is_some() {
                        "Photo or video status"
                    } else {
                        "Text status"
                    },
                );
                theme::text(ui, title, theme::semibold(15.0), palette.text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if path.is_some() {
                            let replace = gettext(locale, "Change media");
                            if theme::soft_button(ui, &palette, Some(Icon::Image), &replace, false)
                                .clicked()
                            {
                                app.actions.push(Action::ComposeStatus { media: true });
                            }
                        } else {
                            status_text_tools(app, ui, &palette);
                        }
                    });
                });
            });
        });

    egui::Panel::bottom("status-compose-footer")
        .frame(Frame::new().inner_margin(Margin::symmetric(18, 12)))
        .show(ui, |ui| {
            if path.is_some() {
                ui.vertical_centered(|ui| {
                    let hint = gettext(locale, "Add a caption");
                    let draft = app.status_composer.as_mut().unwrap();
                    ui.add_enabled(
                        !busy,
                        egui::TextEdit::multiline(&mut draft.text)
                            .hint_text(hint.clone())
                            .desired_rows(2)
                            .desired_width(ui.available_width().min(620.0))
                            .char_limit(700),
                    )
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, !busy, &hint));
                });
                ui.add_space(8.0);
            }
            status_publish_controls(app, ui, &palette, busy);
        });

    let area = ui.available_rect_before_wrap().shrink(16.0);
    if area.is_positive() {
        if let Some(path) = &path {
            status_compose_preview(ui, path, area, locale, &palette);
        } else {
            let draft = app.status_composer.as_mut().unwrap();
            let size = (area.width() * 0.07).clamp(23.0, 54.0);
            let font = match draft.font {
                crate::model::StatusFont::Regular => theme::regular(size),
                crate::model::StatusFont::Bold => theme::bold(size),
                crate::model::StatusFont::Monospace => egui::FontId::monospace(size),
            };
            let width = area.width().min(780.0);
            let rect = Rect::from_center_size(area.center(), vec2(width, area.height()));
            let hint = gettext(locale, "Type a status");
            ui.add_enabled_ui(!busy, |ui| {
                ui.put(
                    rect,
                    egui::TextEdit::multiline(&mut draft.text)
                        .id(egui::Id::unique(super::STATUS_TEXT_DRAFT))
                        .hint_text(egui::RichText::new(hint.as_ref()).color(palette.secondary))
                        .font(font)
                        .text_color(palette.text)
                        .frame(Frame::NONE)
                        .desired_width(width)
                        .min_size(rect.size())
                        .align(egui::Align2::CENTER_CENTER)
                        .char_limit(700),
                )
                .tab_stop(Stop::Composer)
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, !busy, &hint));
            });
        }
    }
}

fn status_text_tools(app: &mut App, ui: &mut egui::Ui, palette: &Palette) {
    use crate::model::StatusFont;
    let locale = app.locale;
    let background = gettext(locale, "Background color");
    let colors = [
        (0xff176654, gettext(locale, "Green")),
        (0xff244677, gettext(locale, "Blue")),
        (0xff593971, gettext(locale, "Purple")),
        (0xff7a3146, gettext(locale, "Red")),
        (0xff42444c, gettext(locale, "Gray")),
    ];
    let color = theme::soft_button(ui, palette, None, &background, false);
    egui::Popup::menu(&color)
        .frame(widgets::menu_frame(&app.palette))
        .show(|ui| {
            let draft = app.status_composer.as_mut().unwrap();
            for (argb, label) in colors {
                let response = ui.add(
                    egui::Button::new(
                        egui::RichText::new(label.as_ref()).color(egui::Color32::WHITE),
                    )
                    .fill(status_color(argb))
                    .selected(draft.background == argb)
                    .min_size(vec2(100.0, 28.0)),
                );
                if response.clicked() {
                    draft.background = argb;
                    ui.close();
                }
            }
        });
    let font = gettext(locale, "Change status font");
    let font_button =
        theme::soft_button(ui, palette, None, "Aa", false).on_hover_text(font.as_ref());
    font_button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &font));
    if font_button.clicked() {
        let draft = app.status_composer.as_mut().unwrap();
        draft.font = match draft.font {
            StatusFont::Regular => StatusFont::Bold,
            StatusFont::Bold => StatusFont::Monospace,
            StatusFont::Monospace => StatusFont::Regular,
        };
    }
    let add_emoji = gettext(locale, "Add emoji");
    let emoji = theme::icon_button(
        ui,
        Icon::Smile,
        19.0,
        palette.secondary,
        palette.text,
        &add_emoji,
    );
    if emoji.clicked() {
        app.picker_search.clear();
        app.emoji_selected = 0;
        app.picker_focus = true;
    }
    let popup_palette = app.palette;
    egui::Popup::menu(&emoji)
        .frame(widgets::menu_frame(&popup_palette))
        .show(|ui| {
            ui.set_width((ui.ctx().content_rect().width() - 32.0).clamp(120.0, 330.0));
            ui.set_height((ui.ctx().content_rect().height() - 96.0).clamp(100.0, 310.0));
            if let Some(emoji) = super::picker::emoji_grid(
                app,
                ui,
                &popup_palette,
                "status-compose-emoji-search",
                "status-compose-emoji-grid",
                "Recent",
            ) {
                let draft = app.status_composer.as_mut().unwrap();
                if draft.text.chars().count() + emoji.chars().count() <= 700 {
                    draft.text.push_str(&emoji);
                }
                ui.close();
                ui.memory_mut(|memory| {
                    memory.request_focus(egui::Id::unique(super::STATUS_TEXT_DRAFT))
                });
            }
        });
}

fn status_publish_controls(app: &mut App, ui: &mut egui::Ui, palette: &Palette, busy: bool) {
    let locale = app.locale;
    let snapshot = app.status_privacy.clone();
    let title = match &snapshot {
        Some(privacy) if privacy.audience == StatusAudience::ExcludedContacts => {
            gettext(locale, "Excluded contacts: {count}")
                .replace("{count}", &privacy.members.len().to_string())
        }
        Some(privacy) if privacy.audience == StatusAudience::SelectedContacts => {
            gettext(locale, "Selected contacts: {count}")
                .replace("{count}", &privacy.members.len().to_string())
        }
        Some(privacy) => audience_label(locale, privacy.audience).into_owned(),
        None => gettext(locale, "Status privacy").into_owned(),
    };
    if !app.status_can_post || !app.is_connected() {
        let notice = if !app.is_connected() {
            gettext(locale, "Connect to WhatsApp to post a status")
        } else if snapshot.is_none() {
            gettext(locale, "Status privacy has not synced from your phone yet.")
        } else if snapshot.as_ref().is_some_and(|privacy| {
            privacy.facebook == Some(true) || privacy.instagram == Some(true)
        }) {
            gettext(
                locale,
                "Turn off Status sharing to Facebook or Instagram on your phone to publish here.",
            )
        } else if snapshot
            .as_ref()
            .is_some_and(|privacy| privacy.audience == StatusAudience::Other)
        {
            gettext(locale, "Edit your custom status audience on your phone.")
        } else {
            gettext(locale, "Choose Only share with to publish from ZapFast.")
        };
        theme::paragraph(ui, notice, theme::regular(12.5), palette.secondary);
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled_ui(!busy, |ui| {
                theme::soft_button(ui, palette, Some(Icon::Lock), &title, false)
            })
            .inner
            .clicked()
        {
            app.actions.push(Action::ShowStatusPrivacy(true));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let enabled = !busy
                && app.is_connected()
                && !app.status_privacy_saving
                && app.status_can_post
                && snapshot.is_some()
                && app
                    .status_composer
                    .as_ref()
                    .is_some_and(crate::model::StatusDraft::has_content);
            let label = gettext(locale, "Post status");
            if ui
                .add_enabled_ui(enabled, |ui| {
                    theme::soft_button(ui, palette, Some(Icon::Send), &label, true)
                })
                .inner
                .tab_stop(Stop::Send)
                .clicked()
                && let Some(privacy) = snapshot
            {
                app.actions.push(Action::PostStatus(privacy));
            }
            if busy || app.status_privacy_saving {
                theme::spinner(ui, 16.0, palette.secondary);
            }
        });
    });
}

fn status_compose_preview(
    ui: &mut egui::Ui,
    path: &Path,
    stage: Rect,
    locale: crate::i18n::Locale,
    palette: &Palette,
) {
    use egui::load::{SizedTexture, TexturePoll};
    let video = mime_guess2::from_path(path).first_raw() == Some("video/mp4");
    let texture = if video {
        match crate::animation::frame(ui, path, stage, false) {
            crate::animation::Frame::Ready(frame) => Some(SizedTexture::from_handle(&frame)),
            crate::animation::Frame::Pending => {
                theme::paint_spinner(ui, stage, 22.0, palette.secondary);
                return;
            }
            _ => None,
        }
    } else {
        match widgets::file_image(ui, path).load_for_size(ui.ctx(), stage.size()) {
            Ok(TexturePoll::Ready { texture }) => Some(texture),
            Ok(TexturePoll::Pending { .. }) => {
                theme::paint_spinner(ui, stage, 22.0, palette.secondary);
                return;
            }
            Err(_) => None,
        }
    };
    if let Some(texture) = texture {
        let scale = (stage.width() / texture.size.x).min(stage.height() / texture.size.y);
        let rect = Rect::from_center_size(stage.center(), texture.size * scale);
        egui::Image::from_texture(texture)
            .corner_radius(8.0)
            .paint_at(ui, rect);
    } else {
        theme::paint_icon(
            ui,
            if video { Icon::Video } else { Icon::Image },
            stage.translate(vec2(0.0, -16.0)),
            32.0,
            palette.secondary,
        );
        let name = path.file_name().map(|name| name.to_string_lossy());
        let label = name.as_deref().unwrap_or("Media");
        let note = gettext(locale, "Preview unavailable");
        let text = format!("{label} · {note}");
        let line = widgets::line(
            ui,
            &text,
            theme::regular(13.5),
            palette.secondary,
            stage.width(),
            1,
        );
        line.paint(
            ui,
            stage.center() + vec2(-line.size().x / 2.0, 16.0),
            palette.secondary,
        );
    }
}
fn row(app: &mut App, ui: &mut egui::Ui, group: &[&StatusPost]) {
    let locale = app.locale;
    let palette = app.palette;
    let latest = group.last().copied();
    let own = latest.is_none_or(|post| post.own);
    let sender = if own {
        app.me
            .as_deref()
            .or_else(|| latest.map(|post| post.key.sender.as_str()))
            .unwrap_or("")
    } else {
        latest.map_or("", |post| post.key.sender.as_str())
    }
    .to_owned();
    let name = if own {
        gettext(locale, "My status").into_owned()
    } else {
        app.display_name(&sender)
    };
    let mut detail = latest.map_or_else(
        || gettext(locale, "Add a status update").into_owned(),
        |post| crate::util::moment_stamp(locale, post.timestamp),
    );
    if group.len() > 1 {
        detail.push_str(" · ");
        detail.push_str(
            &crate::i18n::ngettext(
                locale,
                "{} update",
                "{} updates",
                group.len().min(u32::MAX as usize) as u32,
            )
            .replace("{}", &group.len().to_string()),
        );
    }
    let seen = group.iter().all(|post| post.seen);
    let response = ui
        .push_id(("status-contact", &sender, own), |ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            theme::reveal_focus(&response);
            response.widget_info(|| {
                let state = if latest.is_none() {
                    ""
                } else if seen {
                    "Viewed"
                } else {
                    "Unviewed"
                };
                let label = if state.is_empty() {
                    format!("{name} · {detail}")
                } else {
                    format!("{name} · {detail} · {}", gettext(locale, state))
                };
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
            });
            if ui.is_rect_visible(rect) {
                if response.hovered() || response.has_focus() {
                    widgets::highlight_card(ui, &palette, rect, palette.surface_hover);
                }
                theme::focus_outline(ui, response.id, rect, 8.0);
                let avatar = egui::Rect::from_center_size(
                    rect.left_center() + vec2(29.0, 0.0),
                    Vec2::splat(36.0),
                );
                if let Some(post) = latest {
                    paint_status_preview(ui, post, avatar, &palette);
                } else {
                    let picture = app.avatar(&sender);
                    widgets::paint_avatar(ui, &palette, avatar, &name, &sender, picture.as_deref());
                }
                if latest.is_none() {
                    let badge = egui::Rect::from_center_size(
                        avatar.right_bottom() - vec2(2.0, 2.0),
                        Vec2::splat(17.0),
                    );
                    ui.painter()
                        .circle_filled(badge.center(), 8.5, palette.accent);
                    theme::paint_icon(ui, Icon::Plus, badge, 11.0, contrast(palette.accent));
                } else {
                    paint_ring(ui, avatar, &palette, group);
                }
                let x = avatar.right() + 12.0;
                let width = (rect.right() - x - 8.0).max(1.0);
                let name = widgets::line(ui, &name, theme::semibold(15.0), palette.text, width, 1);
                name.paint(ui, egui::pos2(x, rect.center().y - 17.0), palette.text);
                let detail = widgets::line(
                    ui,
                    &detail,
                    theme::regular(12.0),
                    palette.secondary,
                    width,
                    1,
                );
                detail.paint(ui, egui::pos2(x, rect.center().y + 3.0), palette.secondary);
            }
            response
        })
        .inner;
    if let Some(start) = status_start(group) {
        if response.clicked() {
            app.actions.push(Action::OpenStatus(start.key.clone()));
        }
    } else {
        add_menu(app, ui, &response);
    }
}

pub(super) fn paint_ring(ui: &egui::Ui, avatar: Rect, palette: &Palette, posts: &[&StatusPost]) {
    let radius = avatar.width() / 2.0 + 3.0;
    let color = |seen| if seen { palette.dim } else { palette.accent };
    if posts.len() == 1 || posts.len() > 24 {
        ui.painter().circle_stroke(
            avatar.center(),
            radius,
            Stroke::new(2.0, color(posts.iter().all(|post| post.seen))),
        );
    } else {
        let span = std::f32::consts::TAU / posts.len() as f32;
        for (index, post) in posts.iter().enumerate() {
            let start = -std::f32::consts::FRAC_PI_2 + index as f32 * span + 0.045;
            let points = (0..=16)
                .map(|step| {
                    let angle = start + (span - 0.09) * step as f32 / 16.0;
                    avatar.center() + vec2(angle.cos(), angle.sin()) * radius
                })
                .collect();
            ui.painter().add(egui::Shape::line(
                points,
                Stroke::new(2.0, color(post.seen)),
            ));
        }
    }
}

fn paint_status_preview(
    ui: &egui::Ui,
    post: &StatusPost,
    rect: egui::Rect,
    palette: &theme::Palette,
) {
    let load = |image: egui::Image<'_>| match image.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture),
        _ => None,
    };
    let thumbnail = post.thumbnail.as_deref().and_then(|bytes| {
        let uri = super::conversation::thumbnail_uri(
            ui.ctx(),
            &post.key.sender,
            &post.player_id(),
            bytes,
        );
        load(egui::Image::new(uri))
    });
    let texture = thumbnail.or_else(|| match &post.content {
        Content::Image { media, .. } => media
            .path
            .as_deref()
            .and_then(|path| load(widgets::file_image(ui, path))),
        Content::Video { media, .. } => {
            let path = media.path.as_deref()?;
            let crate::animation::Frame::Ready(frame) =
                crate::animation::frame(ui, path, rect, false)
            else {
                return None;
            };
            Some(egui::load::SizedTexture::from_handle(&frame))
        }
        _ => None,
    });
    if let Some(texture) = texture {
        let crop = texture.size / texture.size.x.min(texture.size.y);
        let inset = vec2((1.0 - 1.0 / crop.x) / 2.0, (1.0 - 1.0 / crop.y) / 2.0);
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO + inset, egui::pos2(1.0, 1.0) - inset);
        egui::Image::from_texture(texture)
            .uv(uv)
            .corner_radius(18.0)
            .paint_at(ui, rect);
        return;
    }
    let (icon, fill) = match &post.content {
        Content::Text { .. } => (Icon::Pencil, status_text_color(post)),
        Content::Image { .. } => (Icon::Image, palette.surface_hover),
        Content::Video { .. } => (Icon::Play, palette.surface_hover),
        Content::Audio { .. } => (Icon::Volume2, palette.surface_hover),
        _ => (Icon::StatusUpdates, palette.surface_hover),
    };
    ui.painter()
        .circle_filled(rect.center(), rect.width() / 2.0, fill);
    if let Content::Text { text, .. } = &post.content {
        let first = text.split_whitespace().next().unwrap_or_default();
        if !first.is_empty() {
            let color = contrast(fill);
            let line = widgets::line(
                ui,
                first,
                theme::semibold(10.0),
                color,
                rect.width() - 9.0,
                1,
            );
            line.paint(ui, rect.center() - line.size() / 2.0, color);
            return;
        }
    }
    theme::paint_icon(ui, icon, rect, 17.0, contrast(fill));
}

fn viewer(app: &mut App, ui: &mut egui::Ui, post: &StatusPost) {
    let locale = app.locale;
    let mut palette = app.palette;
    if let Some(background) = viewer_background(app) {
        palette.text = contrast(background);
        palette.secondary = theme::blend(background, palette.text, 0.84);
        palette.overlay = theme::blend(background, palette.text, 0.105);
        palette.accent = palette.text;
        palette.outline = theme::blend(background, palette.text, 0.33);
        palette.link = theme::readable_on(background, palette.link, palette.text, 4.5);
        let visuals = ui.visuals_mut();
        visuals.override_text_color = Some(palette.text);
        visuals.hyperlink_color = palette.link;
        visuals.extreme_bg_color = theme::blend(background, palette.text, 0.16);
        visuals.widgets.inactive.bg_fill = palette.overlay;
        visuals.widgets.inactive.weak_bg_fill = palette.overlay;
        visuals.widgets.hovered.weak_bg_fill = theme::blend(background, palette.text, 0.22);
    }
    paint_backdrop(app, ui, post);

    let posts = app.status_sequence(&post.key);
    let index = posts
        .iter()
        .position(|item| item.key == post.key)
        .unwrap_or(0);
    let total = posts.len();
    let id = post.player_id();
    let video = matches!(post.content, Content::Video { .. });
    let video_status = app.video.status(&id);
    let audio_status =
        matches!(post.content, Content::Audio { .. }).then(|| app.player.status(&id));
    let timing = app.status_timing();
    let progress = if let Some(status) = &video_status {
        status.fraction()
    } else if let Some(status) = &audio_status {
        if status.total.is_zero() {
            0.0
        } else {
            (status.position.as_secs_f32() / status.total.as_secs_f32()).min(1.0)
        }
    } else {
        timing.map_or(0.0, |(fraction, _)| fraction)
    };
    let playing = timing.is_some_and(|(_, running)| running)
        || (video_status.is_some() && app.video.is_active())
        || audio_status
            .as_ref()
            .is_some_and(|status| status.state == crate::audio::State::Playing);
    let path = post
        .content
        .media()
        .and_then(|media| media.path.as_deref())
        .filter(|path| path.is_file());
    // Use the same playback bar as chat videos. In a narrow viewer keep
    // the compact play and mute buttons beside the sender instead.
    let controls = video_status
        .as_ref()
        .zip(path)
        .filter(|_| video && ui.available_width() >= 260.0);

    Frame::new()
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                if theme::icon_button(
                    ui,
                    Icon::ArrowLeft,
                    18.0,
                    palette.secondary,
                    palette.text,
                    &gettext(
                        locale,
                        if app.status_from_chat {
                            "Back to chats"
                        } else {
                            "Back to status updates"
                        },
                    ),
                )
                .tab_stop(Stop::Back)
                .clicked()
                {
                    app.actions.push(Action::CloseStatus);
                }
                ui.vertical_centered(|ui| {
                    let width = (ui.available_width() - 30.0).clamp(1.0, 660.0);
                    ui.allocate_ui_with_layout(
                        vec2(width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(width);
                            let (track, _) =
                                ui.allocate_exact_size(vec2(width, 4.0), Sense::hover());
                            let gap = 4.0_f32.min(width / (2.0 * total.max(1) as f32));
                            let length = (width - gap * total.saturating_sub(1) as f32)
                                / total.max(1) as f32;
                            for step in 0..total {
                                let segment = egui::Rect::from_min_size(
                                    track.min + vec2(step as f32 * (length + gap), 0.0),
                                    vec2(length, 4.0),
                                );
                                ui.painter().rect_filled(segment, 2.0, palette.outline);
                                let amount = if step < index {
                                    1.0
                                } else if step == index {
                                    progress
                                } else {
                                    0.0
                                };
                                if amount > 0.0 {
                                    ui.painter().rect_filled(
                                        segment.with_max_x(segment.left() + amount * length),
                                        2.0,
                                        palette.accent,
                                    );
                                }
                            }
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                let name = if post.own {
                                    gettext(locale, "My status").into_owned()
                                } else {
                                    app.display_name(&post.key.sender)
                                };
                                let picture = app.avatar(&post.key.sender);
                                widgets::avatar(
                                    ui,
                                    &palette,
                                    &name,
                                    &post.key.sender,
                                    33.0,
                                    picture.as_deref(),
                                );
                                let buttons = if controls.is_some() {
                                    0.0
                                } else if video {
                                    78.0
                                } else {
                                    42.0
                                };
                                let label_width = (ui.available_width() - buttons).max(1.0);
                                ui.allocate_ui_with_layout(
                                    vec2(label_width, 33.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(label_width);
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(name)
                                                    .font(theme::semibold(15.0)),
                                            )
                                            .truncate(),
                                        );
                                        ui.horizontal_wrapped(|ui| {
                                            theme::text(
                                                ui,
                                                crate::util::moment_stamp(locale, post.timestamp),
                                                theme::regular(12.0),
                                                palette.secondary,
                                            );
                                            if post.channel.is_some() {
                                                if app.status_channel_pending {
                                                    ui.spinner();
                                                    ui.label(
                                                        gettext(locale, "Opening channel…")
                                                            .as_ref(),
                                                    );
                                                } else if ui
                                                    .link(gettext(locale, "View channel").as_ref())
                                                    .clicked()
                                                {
                                                    app.actions.push(Action::OpenStatusChannel(
                                                        post.key.clone(),
                                                    ));
                                                }
                                            }
                                        });
                                    },
                                );
                                if controls.is_none() && (post.playable() || timing.is_some()) {
                                    ui.add_enabled_ui(!post.playable() || path.is_some(), |ui| {
                                        let (icon, label) = if playing {
                                            (Icon::Pause, gettext(locale, "Pause"))
                                        } else {
                                            (Icon::Play, gettext(locale, "Play"))
                                        };
                                        if theme::icon_button(
                                            ui,
                                            icon,
                                            17.0,
                                            palette.secondary,
                                            palette.text,
                                            &label,
                                        )
                                        .clicked()
                                        {
                                            app.actions.push(Action::PlayStatus(post.key.clone()));
                                        }
                                        if video {
                                            let (icon, label) = if app.video.muted() {
                                                (Icon::VolumeX, gettext(locale, "Unmute video"))
                                            } else {
                                                (Icon::Volume2, gettext(locale, "Mute video"))
                                            };
                                            if theme::icon_button(
                                                ui,
                                                icon,
                                                17.0,
                                                palette.secondary,
                                                palette.text,
                                                &label,
                                            )
                                            .clicked()
                                            {
                                                app.actions.push(Action::ToggleVideoSound);
                                            }
                                        }
                                    });
                                }
                            });
                        },
                    );
                });
            });
        });

    let caption = match &post.content {
        Content::Image { caption, .. } | Content::Video { caption, .. } => caption.as_deref(),
        _ => None,
    };
    if controls.is_some() || caption.is_some() || post.catalog_music || !post.own {
        egui::Panel::bottom("status-reply-strip")
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin::symmetric(14, 10)))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let width = ui.available_width().min(690.0);
                    ui.allocate_ui_with_layout(
                        vec2(width, 0.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            ui.set_width(width);
                            if let Some((status, path)) = controls {
                                let (bar, _) =
                                    ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                                let mut actions = Vec::new();
                                super::conversation::video_controls(
                                    ui,
                                    &super::conversation::VideoControls {
                                        player: &app.video,
                                        locale,
                                        accent: palette.accent,
                                        expanded: false,
                                        window: false,
                                    },
                                    &id,
                                    path,
                                    bar,
                                    status,
                                    &mut actions,
                                );
                                // The status viewer owns autoplay and the return to chats.
                                app.actions.extend(actions.into_iter().map(
                                    |action| match action {
                                        Action::PlayVideo { .. } => {
                                            Action::PlayStatus(post.key.clone())
                                        }
                                        other => other,
                                    },
                                ));
                            }
                            if caption.is_some() || post.catalog_music {
                                Frame::new()
                                    .fill(palette.overlay)
                                    .corner_radius(10.0)
                                    .inner_margin(Margin::symmetric(12, 6))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        if let Some(text) = caption {
                                            text_with_links(
                                                app, ui, text, 15.0, 0.0, &palette, None,
                                            );
                                        }
                                        if post.catalog_music {
                                            theme::text(
                                                ui,
                                                gettext(locale, "Play catalog music in WhatsApp"),
                                                theme::regular(12.0),
                                                palette.secondary,
                                            );
                                        }
                                    });
                            }
                            if !post.own {
                                status_reply(app, ui, post, &palette);
                            }
                        },
                    );
                });
            });
    }

    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 104.0).clamp(1.0, 900.0);
    let height = (area.height() - 16.0).max(1.0);
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::Center), |ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(("status-post", &post.key))
                .show(ui, |ui| show_post(app, ui, post, height, &palette));
        });
    });
    for (step, icon, x, available, label) in [
        (
            -1,
            Icon::ChevronLeft,
            area.left() + 27.0,
            index > 0,
            gettext(locale, "Previous status"),
        ),
        (
            1,
            Icon::ChevronRight,
            area.right() - 27.0,
            index + 1 < total,
            gettext(locale, "Next status"),
        ),
    ] {
        if available {
            let rect =
                egui::Rect::from_center_size(egui::pos2(x, area.center().y), Vec2::splat(36.0));
            ui.painter()
                .circle_filled(rect.center(), rect.width() / 2.0, palette.overlay);
            let mut button = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            if theme::icon_button(
                &mut button,
                icon,
                21.0,
                palette.secondary,
                palette.text,
                &label,
            )
            .clicked()
            {
                app.actions.push(Action::StepStatus(step));
            }
        }
    }
}

fn paint_backdrop(app: &mut App, ui: &egui::Ui, post: &StatusPost) {
    if !matches!(post.content, Content::Image { .. } | Content::Video { .. }) {
        return;
    }
    if app.status_backdrop.is_none() {
        let thumbnail = post.thumbnail.as_deref().map(|bytes| {
            super::conversation::thumbnail_uri(ui.ctx(), &post.key.sender, &post.player_id(), bytes)
        });
        let photo = match &post.content {
            Content::Image { media, .. } => media.path.as_deref().map(crate::util::image_uri),
            _ => None,
        };
        for uri in thumbnail.into_iter().chain(photo) {
            crate::image_cache::touch(ui.ctx(), &uri);
            if let Ok(egui::load::ImagePoll::Ready { image }) = ui
                .ctx()
                .try_load_image(&uri, egui::load::SizeHint::default())
                && let Some(blurred) = blur_status_image(&image)
            {
                app.status_backdrop = Some(ui.ctx().load_texture(
                    "status-backdrop",
                    blurred,
                    egui::TextureOptions::LINEAR,
                ));
                break;
            }
        }
    }
    if let Some(texture) = &app.status_backdrop {
        let rect = ui.max_rect();
        let size = texture.resolution_vec2();
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let sample = (rect.size() / (size * scale)).min(Vec2::splat(1.0));
        let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), sample);
        ui.painter()
            .image(texture.id(), rect, uv, egui::Color32::WHITE);
        ui.painter()
            .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(152));
    }
}

fn blur_status_image(image: &egui::ColorImage) -> Option<egui::ColorImage> {
    let [width, height] = image.resolution();
    let longer = width.max(height);
    if width == 0 || height == 0 {
        return None;
    }
    let w = (width * 64 / longer).max(1);
    let h = (height * 64 / longer).max(1);
    let small = image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
        let pixel = image.pixels()[(y as usize * height / h) * width + x as usize * width / w];
        image::Rgb([pixel.r(), pixel.g(), pixel.b()])
    });
    let blurred = image::imageops::blur(&small, 5.0);
    Some(egui::ColorImage::from_rgb([w, h], blurred.as_raw()))
}

fn status_reply(app: &mut App, ui: &mut egui::Ui, post: &StatusPost, palette: &theme::Palette) {
    let locale = app.locale;
    ui.add_enabled_ui(!app.status_posting() && app.is_connected(), |ui| {
        ui.horizontal(|ui| {
            let quick = ui.available_width() >= 500.0;
            let reacting = app.status_reacting.contains(&post.key);
            let emoji = theme::icon_button(
                ui,
                Icon::Smile,
                17.0,
                palette.secondary,
                palette.text,
                &gettext(locale, "React with emoji"),
            );
            if emoji.clicked() {
                app.picker_search.clear();
                app.emoji_selected = 0;
                app.picker_focus = true;
            }
            egui::Popup::menu(&emoji)
                .gap(6.0)
                .frame(widgets::menu_frame(palette))
                .show(|ui| {
                    ui.set_width(ui.ctx().content_rect().width().min(360.0) - 24.0);
                    ui.set_height(ui.ctx().content_rect().height().min(390.0) - 70.0);
                    if let Some(emoji) = super::picker::emoji_grid(
                        app,
                        ui,
                        palette,
                        "status-emoji-search",
                        "status-emoji-grid",
                        "Recent",
                    ) {
                        app.actions
                            .push(Action::ReactStatus(post.key.clone(), emoji));
                        ui.close();
                    }
                });
            let sticker = theme::icon_button(
                ui,
                Icon::Sticker,
                17.0,
                palette.secondary,
                palette.text,
                &gettext(locale, "Reply with a sticker"),
            );
            if sticker.clicked() {
                app.sticker_search.clear();
                app.actions.push(Action::LoadStatusStickers);
            }
            egui::Popup::menu(&sticker)
                .gap(6.0)
                .frame(widgets::menu_frame(palette))
                .show(|ui| {
                    ui.set_width(ui.ctx().content_rect().width().min(360.0) - 24.0);
                    if let Some(path) = super::picker::status_sticker(app, ui, palette) {
                        app.actions.push(Action::ReplyStatus(
                            post.key.clone(),
                            StatusReply::Sticker(path),
                        ));
                        ui.close();
                    }
                });
            let hint = gettext(locale, "Reply privately");
            let reply = ui.add(
                egui::TextEdit::singleline(&mut app.status_reply)
                    .id(egui::Id::unique(super::STATUS_REPLY))
                    .hint_text(hint.as_ref())
                    .desired_width(
                        (ui.available_width() - if quick { 178.0 } else { 86.0 }).max(42.0),
                    ),
            );
            reply.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, hint.as_ref())
            });
            let enter = reply.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if enter && !app.status_reply.trim().is_empty() {
                app.actions.push(Action::ReplyStatus(
                    post.key.clone(),
                    StatusReply::Text(app.status_reply.clone()),
                ));
            }
            if quick {
                ui.add_enabled_ui(!reacting, |ui| {
                    for (emoji, label) in [
                        ("😍", gettext(locale, "React with heart eyes")),
                        ("😂", gettext(locale, "React with laughter")),
                        ("😮", gettext(locale, "React with surprise")),
                    ] {
                        let button = ui.add(
                            egui::Button::new(egui::RichText::new(emoji).size(17.0)).frame(false),
                        );
                        button.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label)
                        });
                        if button.on_hover_text(label).clicked() {
                            app.actions
                                .push(Action::ReactStatus(post.key.clone(), emoji.to_owned()));
                        }
                    }
                });
            }
            let repost = ui
                .add_enabled_ui(post.can_repost && app.status_can_post, |ui| {
                    theme::icon_button(
                        ui,
                        Icon::Repeat,
                        17.0,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Repost status"),
                    )
                })
                .inner;
            if !post.can_repost {
                repost.clone().on_disabled_hover_text(gettext(
                    locale,
                    "The author has not enabled reposting",
                ));
            } else if !app.status_can_post {
                repost.clone().on_disabled_hover_text(gettext(
                    locale,
                    "Choose an Only share with audience before reposting",
                ));
            }
            egui::Popup::menu(&repost)
                .gap(6.0)
                .frame(widgets::menu_frame(palette))
                .show(|ui| {
                    ui.set_width(205.0);
                    if widgets::menu_item(
                        ui,
                        palette,
                        Some(Icon::Repeat),
                        &gettext(locale, "Repost to my status"),
                    ) {
                        app.actions.push(Action::RepostStatus(post.key.clone()));
                        ui.close();
                    }
                });
            let liked = app
                .status_reactions
                .get(&post.key)
                .is_some_and(|emoji| emoji == "❤️");
            let label = if liked {
                "Unlike status"
            } else {
                "Like status"
            };
            let color = if liked {
                egui::Color32::from_rgb(255, 104, 132)
            } else {
                palette.secondary
            };
            if ui
                .add_enabled_ui(!reacting, |ui| {
                    theme::icon_button(
                        ui,
                        Icon::Heart,
                        17.0,
                        color,
                        palette.text,
                        &gettext(locale, label),
                    )
                })
                .inner
                .clicked()
            {
                app.actions.push(Action::ReactStatus(
                    post.key.clone(),
                    if liked {
                        String::new()
                    } else {
                        "❤️".to_owned()
                    },
                ));
            }
        });
    });
}

fn show_post(
    app: &mut App,
    ui: &mut egui::Ui,
    post: &StatusPost,
    height: f32,
    palette: &theme::Palette,
) {
    let locale = app.locale;
    let size = egui::vec2(ui.available_width().max(1.0), height);
    let stage = Rect::from_min_size(ui.available_rect_before_wrap().min, size);
    let mut viewed = false;
    let mut loading = false;
    match &post.content {
        Content::Text { text, .. } => {
            viewed = true;
            let background = viewer_background(app);
            text_with_links(app, ui, text, 30.0, height, palette, background);
        }
        Content::Image { media, .. } => {
            if let Some(path) = media_path(app, ui, post, media) {
                let image = widgets::file_image(ui, path).fit_to_exact_size(size);
                match image.load_for_size(ui.ctx(), size) {
                    Ok(egui::load::TexturePoll::Ready { .. }) => {
                        viewed = true;
                        status_media(app, ui, post, image);
                    }
                    Ok(egui::load::TexturePoll::Pending { .. }) => {
                        loading = true;
                        media_preview(ui, post, media, size, None, loading);
                    }
                    Err(_) => {
                        media_preview(ui, post, media, size, None, false);
                        ui.label(gettext(locale, "Could not display this status photo").as_ref());
                        if ui.button(gettext(locale, "Open file").as_ref()).clicked() {
                            app.actions.push(Action::OpenFile(path.to_owned()));
                        }
                    }
                }
            } else {
                loading = matches!(media.state, MediaState::Downloading);
                media_preview(ui, post, media, size, None, loading);
            }
        }
        Content::Video { media, .. } => {
            if let Some(path) = media_path(app, ui, post, media) {
                let id = post.player_id();
                app.video.saw(&id);
                let status = app.video.status(&id);
                loading = status
                    .as_ref()
                    .is_some_and(|status| status.state == crate::video::State::Loading);
                if let Some(status) = &status
                    && let Some(frame) = &status.frame
                {
                    viewed = true;
                    status_media(
                        app,
                        ui,
                        post,
                        egui::Image::from_texture(frame).fit_to_exact_size(size),
                    );
                } else {
                    media_preview(ui, post, media, size, Some(path), loading);
                }
                if status.is_none() && ui.button(gettext(locale, "Open file").as_ref()).clicked() {
                    app.actions.push(Action::OpenFile(path.to_owned()));
                }
            } else {
                loading = matches!(media.state, MediaState::Downloading);
                media_preview(ui, post, media, size, None, loading);
            }
        }
        Content::Audio { media, .. } => {
            if media_path(app, ui, post, media).is_some() {
                let status = app.player.status(&post.player_id());
                viewed = status.position > std::time::Duration::ZERO;
                ui.add_space((height * 0.44).max(1.0));
                theme::icon(ui, Icon::Volume2, 44.0, palette.text);
                ui.label(gettext(locale, "Audio").as_ref());
            } else if matches!(media.state, MediaState::Downloading) {
                loading = true;
                ui.allocate_exact_size(size, Sense::hover());
            }
        }
        _ => {
            ui.label(gettext(locale, "This status cannot be displayed").as_ref());
        }
    }
    if loading {
        let disc = Rect::from_center_size(stage.center(), Vec2::splat(42.0));
        ui.painter()
            .circle_filled(disc.center(), 21.0, egui::Color32::from_black_alpha(160));
        theme::paint_spinner(ui, disc, 26.0, egui::Color32::WHITE);
        ui.interact(disc, ui.scope_id().with("status-loading"), Sense::hover())
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, true, gettext(locale, "Loading"))
            });
    }
    if viewed && (!post.seen || (!post.playable() && app.status_timing().is_none())) {
        app.actions.push(Action::SeeStatus(post.key.clone()));
    }
}

fn status_media(app: &mut App, ui: &mut egui::Ui, post: &StatusPost, image: egui::Image<'_>) {
    let channel = post.channel.is_some();
    if channel || matches!(post.content, Content::Video { .. }) {
        let label = if channel {
            gettext(app.locale, "View channel")
        } else {
            gettext(app.locale, "Play or pause the video")
        };
        let response = ui.add(image.sense(Sense::click()));
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        theme::focus_outline(ui, response.id, response.rect, 6.0);
        if response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(label)
            .clicked()
        {
            app.actions.push(if channel {
                Action::OpenStatusChannel(post.key.clone())
            } else {
                Action::PlayStatus(post.key.clone())
            });
        }
    } else {
        ui.add(image);
    }
}

fn media_preview(
    ui: &mut egui::Ui,
    post: &StatusPost,
    media: &Media,
    size: Vec2,
    video: Option<&Path>,
    centered: bool,
) {
    let (width, height) = match (media.width, media.height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => (width as f32, height as f32),
        _ => (16.0, 9.0),
    };
    let scale = (size.x / width).min(size.y / height);
    let preview = vec2(width * scale, height * scale);
    let slot = if centered {
        vec2(preview.x, size.y)
    } else {
        preview
    };
    let (slot, _) = ui.allocate_exact_size(slot, Sense::hover());
    let rect = Rect::from_center_size(slot.center(), preview);
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().rect_filled(rect, 6.0, egui::Color32::BLACK);
    if let Some(bytes) = post.thumbnail.as_deref() {
        let uri = super::conversation::thumbnail_uri(
            ui.ctx(),
            &post.key.sender,
            &post.player_id(),
            bytes,
        );
        egui::Image::new(uri).corner_radius(6.0).paint_at(ui, rect);
    } else if let Some(video) = video
        && let crate::animation::Frame::Ready(frame) =
            crate::animation::frame(ui, video, rect, false)
    {
        egui::Image::from_texture(&frame)
            .corner_radius(6.0)
            .paint_at(ui, rect);
    }
}

fn text_with_links(
    app: &mut App,
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    height: f32,
    palette: &theme::Palette,
    background: Option<egui::Color32>,
) {
    let link = background.map_or(palette.link, |background| {
        theme::readable_on(background, palette.link, palette.text, 4.5)
    });
    let style = crate::markup::Style {
        size,
        color: palette.text,
        secondary: palette.secondary,
        link,
        mention: palette.accent,
    };
    let laid = crate::markup::layout(ui, text, &[], &style, ui.available_width());
    let size = laid.galley.size();
    let (slot, response) = ui.allocate_exact_size(vec2(size.x, height.max(size.y)), Sense::hover());
    let rect = egui::Rect::from_center_size(slot.center(), size);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, crate::markup::plain(text, &[]))
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    crate::markup::paint(ui, &laid, rect.min, palette.text);
    for (index, (range, url)) in laid.links.iter().enumerate() {
        let Some(target) = crate::safety::external_url(url) else {
            continue;
        };
        for (part, (_, bounds)) in
            crate::bidi::char_bounds_by_row(&laid.galley, range.start, range.end)
                .into_iter()
                .enumerate()
        {
            let bounds = bounds.translate(rect.min.to_vec2());
            let sense = if part == 0 {
                Sense::click()
            } else {
                Sense::CLICK
            };
            let link = ui
                .interact(bounds, response.id.with((index, part)), sense)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if part == 0 {
                link.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &target));
                theme::reveal_focus(&link);
                theme::focus_outline(ui, link.id, bounds, 2.0);
            }
            if link.clicked() {
                app.actions.push(Action::OpenUrl(target.clone()));
            }
        }
    }
}

fn media_path<'a>(
    app: &mut App,
    ui: &mut egui::Ui,
    post: &StatusPost,
    media: &'a Media,
) -> Option<&'a Path> {
    if let Some(path) = media.path.as_deref().filter(|path| path.is_file()) {
        return Some(path);
    }
    if matches!(media.state, MediaState::Downloading) {
        return None;
    }
    let locale = app.locale;
    if matches!(media.state, MediaState::Failed(_)) {
        ui.label(gettext(locale, "Could not download this status").as_ref());
    }
    if ui
        .add_enabled(
            app.is_connected(),
            egui::Button::new(
                if matches!(media.state, MediaState::Failed(_)) {
                    gettext(locale, "Retry download")
                } else {
                    gettext(locale, "Download")
                }
                .as_ref(),
            ),
        )
        .clicked()
    {
        app.actions.push(Action::DownloadStatus(post.key.clone()));
    }
    None
}

fn contrast(background: egui::Color32) -> egui::Color32 {
    let linear = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = 0.2126 * linear(background.r())
        + 0.7152 * linear(background.g())
        + 0.0722 * linear(background.b());
    if luminance > 0.179 {
        egui::Color32::BLACK
    } else {
        egui::Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StatusKey;

    fn fixture_status() -> StatusPost {
        StatusPost {
            key: StatusKey {
                sender: "15550000002@s.whatsapp.net".into(),
                id: "fixture".into(),
            },
            timestamp: 0,
            own: false,
            seen: true,
            color: None,
            catalog_music: false,
            channel: Some(crate::model::StatusChannel {
                id: "123@newsletter".into(),
                server_id: None,
            }),
            can_repost: false,
            thumbnail: None,
            content: Content::text("Fixture status"),
        }
    }

    #[test]
    fn downloading_a_status_centers_the_spinner_in_the_media_area() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let mut post = fixture_status();
        post.seen = false;
        post.content = Content::Image {
            caption: None,
            media: Media {
                mime: "image/jpeg".into(),
                size: 0,
                width: Some(1600),
                height: Some(900),
                album: None,
                path: None,
                state: MediaState::Downloading,
            },
            motion: None,
        };
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let palette = app.palette;
        let mut center = egui::Pos2::ZERO;
        let height = 540.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 680.0))),
                ..Default::default()
            },
            |ui| {
                ui.vertical_centered(|ui| {
                    let area = ui.available_rect_before_wrap();
                    center = egui::pos2(area.center().x, area.top() + height / 2.0);
                    show_post(&mut app, ui, &post, height, &palette);
                });
            },
        );
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Circle(disc)
                if disc.radius == 21.0 && disc.center.distance(center) < 1.0)
        }));
        assert!(!app.actions.contains(&Action::SeeStatus(post.key)));
    }

    #[test]
    fn chat_avatar_status_starts_at_the_first_unviewed_update() {
        let now = 100_000;
        let mut viewed = fixture_status();
        viewed.timestamp = now - 20;
        let mut fresh = viewed.clone();
        fresh.key.id = "fresh".into();
        fresh.timestamp = now - 10;
        fresh.seen = false;
        let mut expired = fresh.clone();
        expired.timestamp = now - crate::model::STATUS_LIFETIME;
        let mut own = fresh.clone();
        own.own = true;
        let mut other = fresh.clone();
        other.key.sender = "15550000003@s.whatsapp.net".into();
        let sender = viewed.key.sender.clone();
        let posts = [fresh, other, expired, viewed, own];
        let active = contact_posts(&posts, &sender, now);
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].key.id, "fixture");
        assert_eq!(status_start(&active).unwrap().key.id, "fresh");
    }

    #[test]
    fn chat_avatar_opens_unviewed_status_and_returns_to_the_chat_when_seen() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(dir.path()),
            crate::settings::Settings::default(),
        );
        let mut post = fixture_status();
        post.timestamp = crate::util::now();
        post.seen = false;
        let key = post.key.clone();
        let chat = crate::model::Chat::new(key.sender.clone(), "Fixture contact".into());
        app.statuses.push(post);
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let frame = |app: &mut App, events| {
            let mut point = egui::Pos2::ZERO;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340.0, 320.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let row = crate::ui::chats::row(app, ui, &chat);
                    point = row.rect.left_center() + vec2(38.0, 0.0);
                },
            );
            output.textures_delta.clear();
            point
        };
        let click = |app: &mut App| {
            let at = frame(app, Vec::new());
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            std::mem::take(&mut app.actions)
        };
        assert_eq!(click(&mut app), vec![Action::OpenChatStatus(key)],);
        app.statuses[0].seen = true;
        assert_eq!(click(&mut app), vec![Action::OpenChat(chat.id.clone())]);
    }

    #[test]
    fn clicking_forwarded_status_media_opens_its_channel() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let post = fixture_status();
        let texture = ctx.load_texture(
            "fixture-status",
            egui::ColorImage::example(),
            Default::default(),
        );
        let pos = egui::pos2(24.0, 24.0);
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    status_media(&mut app, ui, &post, egui::Image::from_texture(&texture));
                },
            );
            output.textures_delta.clear();
        };
        frame(Vec::new());
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        assert!(app.actions.contains(&Action::OpenStatusChannel(post.key)));
    }

    #[test]
    fn enter_submits_a_private_status_reply() {
        let directory = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(directory.path()),
            crate::settings::Settings::default(),
        );
        app.link = crate::backend::LinkStatus::Connected;
        app.status_reply = "A private reply".into();
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let post = fixture_status();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let palette = app.palette;
                    status_reply(&mut app, ui, &post, &palette);
                },
            );
            output.textures_delta.clear();
        };
        frame(Vec::new());
        ctx.memory_mut(|memory| memory.request_focus(egui::Id::unique(super::super::STATUS_REPLY)));
        frame(Vec::new());
        frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(app.actions.contains(&Action::ReplyStatus(
            post.key,
            StatusReply::Text("A private reply".into())
        )));
    }

    #[test]
    fn status_backdrop_keeps_portrait_proportions() {
        let source = egui::ColorImage::filled([120, 240], egui::Color32::from_rgb(18, 111, 158));
        let blurred = blur_status_image(&source).unwrap();
        assert_eq!(blurred.resolution(), [32, 64]);
        assert_eq!(blurred.pixels()[0], source.pixels()[0]);
    }

    #[test]
    fn privacy_picker_only_lists_saved_people_and_preserves_existing_rules() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        );
        for (id, name) in [
            ("1@s.whatsapp.net", Some("Ada")),
            ("2@lid", Some("+62••••03")),
            ("3@s.whatsapp.net", None),
            ("1@newsletter", Some("Newsletter")),
        ] {
            app.contacts.insert(
                id.into(),
                crate::model::Contact {
                    id: id.into(),
                    full_name: name.map(str::to_owned),
                    push_name: Some("Profile name".into()),
                    ..Default::default()
                },
            );
        }
        app.status_privacy_members.insert("4@s.whatsapp.net".into());
        assert_eq!(
            privacy_contacts(&app),
            [("Ada".into(), "1@s.whatsapp.net".into())]
        );
        assert!(app.status_privacy_members.contains("4@s.whatsapp.net"));
    }

    #[test]
    fn one_status_row_per_contact_opens_the_first_unviewed_update() {
        let post = |sender: &str, timestamp, seen| StatusPost {
            key: StatusKey {
                sender: sender.into(),
                id: format!("status-{timestamp}"),
            },
            timestamp,
            own: false,
            seen,
            color: None,
            catalog_music: false,
            channel: None,
            can_repost: false,
            thumbnail: None,
            content: Content::text("Fixture status"),
        };
        let posts = [
            post("Ada", 30, false),
            post("Grace", 15, true),
            post("Ada", 20, true),
        ];
        let groups = status_groups(&posts);
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[0]
                .iter()
                .map(|post| post.timestamp)
                .collect::<Vec<_>>(),
            [20, 30]
        );
        assert_eq!(status_start(&groups[0]).unwrap().timestamp, 30);
        assert!(groups[1].iter().all(|post| post.seen));
    }

    #[test]
    fn clicking_a_bare_website_in_status_queues_the_validated_url() {
        let root = tempfile::tempdir().unwrap();
        let (mut app, _) = App::headless(
            crate::paths::AppDirs::under(root.path()),
            crate::settings::Settings::default(),
        );
        let ctx = egui::Context::default();
        app.attach(&ctx);
        let mut render = |events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(600.0, 350.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let palette = app.palette;
                    text_with_links(
                        &mut app,
                        ui,
                        "example.org/garden",
                        24.0,
                        210.0,
                        &palette,
                        None,
                    );
                },
            )
        };
        let mut output = render(Vec::new());
        output.textures_delta.clear();
        let pos = output
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Text(text) if text.galley.text() == "example.org/garden" => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            })
            .expect("link text is drawn");
        for pressed in [true, false] {
            let mut output = render(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            output.textures_delta.clear();
        }
        assert!(
            app.actions
                .contains(&Action::OpenUrl("https://example.org/garden".into()))
        );
    }
}
