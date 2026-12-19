use super::*;

pub(super) fn metadata_tags(
    participants: &[whatsapp_rust::GroupParticipant],
) -> Vec<(ChatId, String, i64)> {
    participants
        .iter()
        .filter_map(|member| {
            let details = member.details.as_deref()?;
            let tag = details.participant_label.as_deref().unwrap_or("").trim();
            if tag.is_empty() && details.participant_label_mtime.is_none() {
                return None;
            }
            let id = member
                .phone_number
                .as_ref()
                .unwrap_or(&member.jid)
                .to_non_ad_string();
            let updated = details
                .participant_label_mtime
                .and_then(|at| i64::try_from(at).ok())
                .unwrap_or(0);
            valid_tag(tag).then(|| (id, tag.to_owned(), updated))
        })
        .collect()
}

fn valid_tag(tag: &str) -> bool {
    tag.chars().count() <= crate::model::MEMBER_TAG_LIMIT && !tag.chars().any(char::is_control)
}

pub(super) fn member_tag_of(base: &wa::Message, at: i64) -> Option<(&str, i64)> {
    let label = base
        .protocol_message
        .as_option()
        .filter(|message| {
            message.r#type == Some(wa::message::protocol_message::Type::GROUP_MEMBER_LABEL_CHANGE)
        })
        .and_then(|message| message.member_label.as_option())
        .or_else(|| context_of(base).and_then(|context| context.member_label.as_option()))?;
    let tag = label.label.as_deref()?.trim();
    let timestamp = label.label_timestamp.unwrap_or(at);
    (timestamp > 0 && valid_tag(tag)).then_some((tag, timestamp))
}

impl Worker {
    pub(super) fn apply_member_tags(
        &self,
        chat: &str,
        leave_generation: u64,
        entries: Vec<(ChatId, String, i64)>,
    ) {
        if self.leave_generation.get(chat).copied().unwrap_or_default() != leave_generation {
            return;
        }
        let mut changed = false;
        for (member, tag, at) in entries {
            changed |= self
                .archive
                .save_member_tag(chat, &self.canonical_str(&member), &tag, at)
                .unwrap_or(false);
        }
        if changed {
            self.emit_chat(chat);
        }
    }

    pub(super) fn file_member_tag(&self, chat: &str, member: &str, tag: &str, at: i64) {
        if self
            .archive
            .save_member_tag(chat, member, tag, at)
            .unwrap_or(false)
        {
            self.emit_chat(chat);
        }
    }

    pub(super) fn set_member_tag(&self, chat: ChatId, tag: String) {
        let tag = tag.trim().to_owned();
        let target = Self::jid_of(&chat).filter(|jid| jid.is_group());
        let Some((client, jid)) =
            self.client.clone().zip(target).filter(|_| {
                self.privacy_ready && self.destination_writable(&chat) && valid_tag(&tag)
            })
        else {
            self.emit(Event::MemberTagSaved {
                chat,
                success: false,
            });
            return;
        };
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let at = crate::util::now();
            let groups = client.groups();
            let success = groups
                .fetch_metadata(&jid)
                .await
                .is_ok_and(|metadata| metadata.participant_label_enabled)
                && groups.update_member_label(jid, tag.clone()).await.is_ok();
            let _ = commands.send(Command::MemberTagSent {
                session,
                chat,
                tag,
                at,
                success,
            });
        });
    }

    pub(super) fn member_tag_sent(&self, chat: &str, tag: &str, at: i64, success: bool) {
        if success {
            self.file_member_tag(chat, &self.me(), tag, at);
        }
        self.emit(Event::MemberTagSaved {
            chat: chat.to_owned(),
            success,
        });
    }
}
