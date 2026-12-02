use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Dialog, SpaceKind};
use crate::theme::{self, Icon};

use super::focus::{Stop, TabStop};
use super::{chats, widgets};

pub(super) fn show(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let palette = app.palette;
    egui::ScrollArea::vertical()
        .id_salt("community-groups")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            let kind = SpaceKind::Community;
            let label = gettext(locale, kind.create_label());
            ui.add_enabled_ui(app.can_create_space(kind), |ui| {
                if chats::action_row(app, ui, Icon::Plus, label.as_ref())
                    .tab_stop(Stop::CommunityList(0))
                    .clicked()
                {
                    app.actions
                        .push(Action::ShowDialog(Dialog::CreateSpace(kind)));
                }
            });

            let communities = app.communities.clone();
            let mut visible = 0;
            let mut next_stop = 1;
            for community in &communities {
                if app.chat(&community.id).is_some_and(|chat| chat.locked) {
                    continue;
                }
                visible += 1;
                ui.push_id(&community.id, |ui| {
                    ui.add_space(8.0);
                    ui.separator();
                    let name = if community.name.trim().is_empty() {
                        gettext(locale, "Community").into_owned()
                    } else {
                        community.name.clone()
                    };
                    egui::Frame::new()
                        .inner_margin(egui::Margin::symmetric(14, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                theme::icon(ui, Icon::Users, 22.0, palette.accent);
                                ui.add_space(6.0);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&name).font(theme::semibold(16.0)),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    let groups: Vec<_> = app.community_chats(community).cloned().collect();
                    let expanded_id = ui.id().with("show-all");
                    let expanded = ui
                        .data(|data| data.get_temp::<bool>(expanded_id))
                        .unwrap_or(false);
                    let limit = if expanded { groups.len() } else { 2 };
                    for chat in groups.iter().take(limit) {
                        ui.push_id(&chat.id, |ui| {
                            chats::row(app, ui, chat).tab_stop(Stop::CommunityList(next_stop));
                        });
                        next_stop += 1;
                    }
                    if groups.len() > 2 {
                        let label = gettext(
                            locale,
                            if expanded {
                                "Show fewer groups"
                            } else {
                                "View all groups"
                            },
                        );
                        if chats::action_row(app, ui, Icon::ChevronDown, label.as_ref())
                            .tab_stop(Stop::CommunityList(next_stop))
                            .clicked()
                        {
                            ui.data_mut(|data| data.insert_temp(expanded_id, !expanded));
                        }
                        next_stop += 1;
                    }
                });
            }
            if visible == 0 {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::Users,
                    gettext(locale, "No communities to show").as_ref(),
                    gettext(locale, "Communities you join appear here.").as_ref(),
                );
            }
        });
}

pub(super) fn empty_detail(app: &App, ui: &mut egui::Ui) {
    widgets::empty_state(
        ui,
        &app.palette,
        Icon::Users,
        gettext(app.locale, "Community groups").as_ref(),
        gettext(app.locale, "Select a group to open its conversation.").as_ref(),
    );
}
