use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, phone_of};
use crate::theme::{self, Icon};

fn heading(app: &mut App, ui: &mut egui::Ui, icon: Icon, title: &'static str) {
    let palette = app.palette;
    ui.horizontal(|ui| {
        theme::icon(ui, icon, 20.0, palette.accent);
        theme::text(
            ui,
            gettext(app.locale, title),
            theme::bold(18.0),
            palette.text,
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(
                ui,
                Icon::X,
                16.0,
                palette.secondary,
                palette.text,
                &gettext(app.locale, "Close"),
            )
            .clicked()
            {
                app.actions.push(Action::CloseDialog);
            }
        });
    });
    ui.add_space(6.0);
}

pub(super) fn share_contact(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    heading(app, ui, Icon::Contact, "Share contact");
    let locale = app.locale;
    let palette = app.palette;
    ui.add(
        egui::TextEdit::singleline(&mut app.attachment_contact_search)
            .id_salt("attachment-contact-search")
            .desired_width(f32::INFINITY)
            .hint_text(gettext(locale, "Search contacts")),
    );
    let needle = crate::util::search_key(app.attachment_contact_search.trim());
    let contacts: Vec<_> = super::dialogs::saved_contact_choices(app, &needle)
        .into_iter()
        .filter(|contact| {
            phone_of(&contact.id)
                .and_then(crate::util::international_phone)
                .is_some()
        })
        .collect();
    if contacts.is_empty() {
        theme::text(
            ui,
            gettext(locale, "No matching contacts"),
            theme::regular(13.0),
            palette.secondary,
        );
    } else {
        let height = (ui.ctx().content_rect().height() - 210.0).clamp(75.0, 300.0);
        egui::ScrollArea::vertical()
            .id_salt("attachment-contacts")
            .max_height(height)
            .show_rows(ui, 40.0, contacts.len(), |ui, range| {
                for contact in &contacts[range] {
                    let name = app.display_name(&contact.id);
                    let avatar = app.avatar(&contact.id);
                    ui.push_id(&contact.id, |ui| {
                        ui.horizontal(|ui| {
                            super::widgets::avatar(
                                ui,
                                &palette,
                                &name,
                                &contact.id,
                                32.0,
                                avatar.as_deref(),
                            );
                            let selected =
                                app.attachment_contact_selection.as_ref() == Some(&contact.id);
                            let response = ui.add_sized(
                                [ui.available_width(), 36.0],
                                egui::Button::selectable(selected, &name),
                            );
                            if response.clicked() {
                                app.attachment_contact_selection = Some(contact.id.clone());
                            }
                        });
                    });
                }
            });
    }
    ui.separator();
    let selection = app.attachment_contact_selection.clone();
    ui.horizontal(|ui| {
        if let Some(contact) = &selection {
            ui.add(egui::Label::new(app.display_name(contact)).truncate());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(selection.is_some() && app.link.is_connected(), |ui| {
                if theme::soft_button(
                    ui,
                    &palette,
                    Some(Icon::Send),
                    &gettext(locale, "Send contact"),
                    true,
                )
                .clicked()
                    && let Some(contact) = selection
                {
                    app.actions.push(Action::ShareContact {
                        chat: chat.to_owned(),
                        contact,
                    });
                }
            });
        });
    });
}

pub(super) fn create_event(app: &mut App, ui: &mut egui::Ui, chat: &str) {
    heading(app, ui, Icon::Calendar, "Create event");
    let locale = app.locale;
    let palette = app.palette;
    let pending = app.chat_event_pending.is_some();
    ui.add_enabled_ui(!pending, |ui| {
        let draft = &mut app.chat_event_draft;
        theme::text(
            ui,
            gettext(locale, "Event name"),
            theme::medium(13.0),
            palette.secondary,
        );
        ui.add(
            egui::TextEdit::singleline(&mut draft.name)
                .char_limit(100)
                .desired_width(f32::INFINITY),
        );
        theme::text(
            ui,
            gettext(locale, "Description (optional)"),
            theme::medium(13.0),
            palette.secondary,
        );
        ui.add(
            egui::TextEdit::multiline(&mut draft.description)
                .desired_rows(3)
                .char_limit(1000)
                .desired_width(f32::INFINITY),
        );
        theme::text(
            ui,
            gettext(locale, "Start time (local)"),
            theme::medium(13.0),
            palette.secondary,
        );
        ui.add(
            egui::TextEdit::singleline(&mut draft.start)
                .char_limit(16)
                .hint_text("YYYY-MM-DD HH:MM")
                .desired_width(f32::INFINITY),
        );
    });
    let draft = &app.chat_event_draft;
    let starts_at = event_start(&draft.start).filter(|timestamp| *timestamp > crate::util::now());
    if !draft.start.is_empty() && starts_at.is_none() {
        theme::text(
            ui,
            gettext(
                locale,
                "Enter a future date and time in YYYY-MM-DD HH:MM format.",
            ),
            theme::regular(12.0),
            palette.danger,
        );
    }
    let valid =
        !pending && !draft.name.trim().is_empty() && starts_at.is_some() && app.link.is_connected();
    let label = if pending { "Sending…" } else { "Send event" };
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_enabled_ui(valid, |ui| {
            if theme::soft_button(
                ui,
                &palette,
                Some(Icon::Send),
                &gettext(locale, label),
                true,
            )
            .clicked()
                && let Some(starts_at) = starts_at
            {
                app.actions.push(Action::CreateChatEvent {
                    chat: chat.to_owned(),
                    name: app.chat_event_draft.name.trim().to_owned(),
                    description: app.chat_event_draft.description.trim().to_owned(),
                    starts_at,
                });
            }
        });
    });
}

fn event_start(text: &str) -> Option<i64> {
    let datetime = text.trim().parse::<jiff::civil::DateTime>().ok()?;
    let local = jiff::tz::TimeZone::system()
        .into_ambiguous_zoned_datetime(datetime)
        .unambiguous()
        .ok()?;
    Some(local.timestamp().as_second())
}
