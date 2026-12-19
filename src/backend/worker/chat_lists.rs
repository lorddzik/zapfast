use super::*;

const PREFIX: &str = "wa-list:";
const SNAPSHOT: &str = "whatsapp_lists_snapshot";

fn list_kind(action: &wa::sync_action_value::LabelEditAction) -> Option<&'static str> {
    use wa::sync_action_value::label_edit_action::ListType;
    Some(match action.r#type? {
        ListType::UNREAD => "unread",
        ListType::GROUPS => "groups",
        ListType::FAVORITES => "favorites",
        ListType::COMMUNITY => "communities",
        ListType::CHANNELS => "channels",
        ListType::ONE_ON_ONE => "private",
        ListType::CUSTOM | ListType::NONE => "members",
        _ => "unsupported",
    })
}

impl Worker {
    pub(super) fn recover_chat_lists(&self) {
        if self.archive.meta(SNAPSHOT).ok().flatten().is_some() {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            use whatsapp_rust::{AppStateResyncMode, WAPatchName};
            let complete = client
                .resync_app_state([WAPatchName::Regular], AppStateResyncMode::Snapshot)
                .await
                .is_ok_and(|report| report.synced.contains(&WAPatchName::Regular));
            let _ = commands.send(Command::ChatListsSynced { session, complete });
        });
    }

    pub(super) fn chat_lists_synced(&self) {
        let _ = self.archive.set_meta(SNAPSHOT, "1");
    }

    pub(super) fn chat_list_updated(&mut self, update: &wa_events::LabelEditUpdate) {
        let action = &update.action;
        let kind = list_kind(action);
        let active = if action.deleted == Some(true) || kind == Some("unsupported") {
            Some(false)
        } else {
            action.is_active
        };
        let id = format!("{PREFIX}{}", update.label_id);
        let name = action.name.as_deref().map(str::trim);
        let at = update.action_timestamp.map_or(0, |at| at.as_millis());
        if self
            .archive
            .save_whatsapp_list(&id, name, kind, action.order_index, active, at)
            .is_ok()
        {
            self.emit_chats();
        }
    }

    pub(super) fn chat_list_member_updated(&self, update: &wa_events::LabelAssociationUpdate) {
        let Some(member) = update.action.labeled else {
            return;
        };
        let id = format!("{PREFIX}{}", update.label_id);
        let chat = self.canonical(&update.chat_jid);
        let at = update.action_timestamp.map_or(0, |at| at.as_millis());
        if self
            .archive
            .save_whatsapp_list_membership(&id, &chat, member, at)
            .is_ok()
        {
            self.emit_chat(&chat);
        }
    }

    pub(super) fn create_whatsapp_list(&self, name: String) {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > crate::archive::NAME_LIMIT {
            self.emit(Event::Error(
                crate::i18n::gettext(self.locale, "Enter a list name").into_owned(),
            ));
            return;
        }
        let Some(client) = self.client.clone().filter(|_| self.privacy_ready) else {
            return;
        };
        let id = ((rand::random::<u32>() & 0x7fff_ffff).max(1)).to_string();
        let mut value = wa::SyncActionValue::default();
        value.timestamp = Some(jiff::Timestamp::now().as_millisecond());
        let mut action = wa::sync_action_value::LabelEditAction::default();
        action.name = Some(name.to_owned());
        action.color = Some(0);
        action.r#type = Some(wa::sync_action_value::label_edit_action::ListType::CUSTOM);
        action.is_active = Some(true);
        action.deleted = Some(false);
        value.label_edit_action = MessageField::some(action);
        let events = self.events.clone();
        let waker = self.waker.clone();
        let locale = self.locale;
        tokio::spawn(async move {
            let event = match client
                .send_app_state_action(&whatsapp_rust::schemas::LABEL_EDIT, &[&id], &value)
                .await
            {
                Ok(()) => Event::WhatsAppListCreated,
                Err(_) => Event::Error(
                    crate::i18n::gettext(locale, "Could not create the WhatsApp list").into_owned(),
                ),
            };
            let _ = events.send(event);
            waker.wake();
        });
    }

    pub(super) fn set_whatsapp_list_membership(&self, chat: ChatId, list: String, member: bool) {
        let Some(id) = list.strip_prefix(PREFIX).map(str::to_owned) else {
            return;
        };
        if !self.privacy_ready
            || !self.archive.whatsapp_lists().is_ok_and(|lists| {
                lists.iter().any(|known| {
                    known.id == list && known.rule == crate::model::WhatsAppListRule::Members
                })
            })
        {
            return;
        }
        self.tell_phone(&chat, move |client, jid| async move {
            let lists = client.labels();
            if member {
                lists.add_chat_label(&id, &jid).await
            } else {
                lists.remove_chat_label(&id, &jid).await
            }
            .map_err(|_| "Could not update the WhatsApp list".into())
        });
    }
}
