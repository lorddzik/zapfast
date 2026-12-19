use super::*;
use crate::model::{ChannelDetails, ChannelReaction, ChannelUpdate};

pub(super) fn channel_details(metadata: &whatsapp_rust::NewsletterMetadata) -> ChannelDetails {
    use whatsapp_rust::{NewsletterRole, NewsletterState};
    ChannelDetails {
        followers: metadata.subscriber_count,
        link: metadata
            .invite_code
            .as_deref()
            .and_then(|code| channel_update_url(code, None)),
        can_publish: metadata.state == NewsletterState::Active
            && matches!(
                metadata.role,
                Some(NewsletterRole::Owner | NewsletterRole::Admin)
            ),
    }
}

pub(super) fn question_content(message: &wa::Message) -> Option<Content> {
    if let Some(body) = question_body(message) {
        let content = classify(body)?;
        if message.question_reply_message.is_unset()
            && let Content::Text {
                text,
                preview: None,
            } = content
        {
            return Some(Content::channel_question(text));
        }
        return Some(content);
    }
    let text = message
        .question_response_message
        .as_option()?
        .text
        .as_deref()?;
    (!text.trim().is_empty()).then(|| Content::Text {
        text: text.to_owned(),
        preview: None,
    })
}

pub(super) fn channel_update_url(code: &str, server_id: Option<u64>) -> Option<String> {
    if code.is_empty() || !code.bytes().all(|ch| ch.is_ascii_alphanumeric()) {
        return None;
    }
    let url = format!("https://www.whatsapp.com/channel/{code}");
    Some(match server_id.filter(|id| *id > 0) {
        Some(id) => format!("{url}/{id}"),
        None => url,
    })
}

pub(super) fn question_body(message: &wa::Message) -> Option<&wa::Message> {
    message
        .question_reply_message
        .as_option()
        .or(message.question_message.as_option())?
        .message
        .as_option()
        .map(|message| message.base_message())
}

pub(super) fn question_quote(
    message: &wa::Message,
    post_id: impl FnOnce(u64) -> Option<String>,
) -> Option<Quoted> {
    let reply = message
        .question_reply_message
        .as_option()?
        .message
        .as_option()?;
    let quote = context_of(reply.base_message())?
        .question_reply_quoted_message
        .as_option()?;
    let response = classify(quote.quoted_response.as_option()?)?;
    let summary = response.summary();
    if summary.trim().is_empty() || response.is_placeholder() {
        return None;
    }
    let title = quote
        .quoted_question
        .as_option()
        .and_then(classify)
        .filter(|content| !content.is_placeholder())
        .map(|content| content.summary())
        .unwrap_or_default();
    Some(Quoted {
        chat: None,
        id: quote
            .server_question_id
            .and_then(|id| u64::try_from(id).ok())
            .and_then(post_id)
            .unwrap_or_default(),
        sender: String::new(),
        sender_name: Some(title),
        summary,
        labelled: Some(response.labelled()),
        mentions: Vec::new(),
    })
}

impl Worker {
    pub(super) fn channel_question_quote(
        &self,
        chat: &str,
        message: &wa::Message,
    ) -> Option<Quoted> {
        if !chat.ends_with("@newsletter") {
            return None;
        }
        question_quote(message, |server_id| {
            self.archive.channel_post(chat, server_id).ok().flatten()
        })
    }

    pub(super) fn backfill_channel_questions(&mut self) {
        const KEY: &str = "channel_questions";
        if self.archive.meta(KEY).ok().flatten().as_deref() == Some("3") {
            return;
        }
        let Ok(rows) = self.archive.channel_messages_with_raw() else {
            log::warn!("could not load archived channel posts for question recovery");
            return;
        };
        let mut updated = false;
        let mut failed = false;
        for (chat, id, raw) in rows {
            let Ok(message) = wa::Message::decode_from_slice(&raw) else {
                continue;
            };
            let base = message_envelope(&message);
            let Some(mut content) = question_content(base) else {
                continue;
            };
            let mut row = match self.archive.message(&chat, &id) {
                Ok(Some(row)) if !row.edited && !matches!(row.content, Content::Revoked) => row,
                Err(_) => {
                    failed = true;
                    continue;
                }
                _ => continue,
            };
            content.keep_local_paths(&row.content);
            row.quoted = self.channel_question_quote(&chat, base).or(row.quoted);
            row.thumbnail = thumbnail_of(base).or(row.thumbnail);
            row.content = content;
            match self.archive.insert_message(&row, None) {
                Ok(()) => updated = true,
                Err(_) => failed = true,
            }
        }
        if updated {
            self.emit_chats();
        }
        if failed {
            log::warn!("some archived channel questions could not be updated");
        } else if self.archive.set_meta(KEY, "3").is_err() {
            log::warn!("could not mark channel question recovery complete");
        }
    }

    pub(super) fn open_channel_question(&self, chat: ChatId, id: &str) {
        if !self.privacy_ready
            || !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|row| row.is_channel() && !row.left)
        {
            return;
        }
        let valid = self
            .archive
            .message(&chat, id)
            .ok()
            .flatten()
            .is_some_and(|row| !matches!(row.content, Content::Revoked))
            && self
                .archive
                .raw(&chat, id)
                .ok()
                .flatten()
                .and_then(|raw| wa::Message::decode_from_slice(&raw).ok())
                .is_some_and(|raw| message_envelope(&raw).question_message.is_set());
        if !valid {
            return;
        }
        let (Some(client), Some(jid)) = (self.client.clone(), Self::jid_of(&chat)) else {
            self.emit(Event::ChannelQuestionLink {
                chat,
                result: Err("Connect to WhatsApp to open the channel"),
            });
            return;
        };
        let server_id = self.archive.channel_server_id(&chat, id).ok().flatten();
        let events = self.events.clone();
        tokio::spawn(async move {
            let result = client
                .newsletter()
                .get_metadata(&jid)
                .await
                .ok()
                .and_then(|metadata| {
                    channel_update_url(metadata.invite_code.as_deref()?, server_id)
                })
                .ok_or("Could not open the question. Find the channel in WhatsApp to respond.");
            let _ = events.send(Event::ChannelQuestionLink { chat, result });
        });
    }

    pub(super) fn remember_followed_channels(
        &mut self,
        generation: u64,
        channels: Vec<(ChatId, String)>,
    ) {
        if generation != self.channel_list_generation {
            return;
        }
        let mut changed = false;
        for (id, name) in channels {
            if ChatKind::from_id(&id) == ChatKind::Broadcast
                && id.ends_with("@newsletter")
                && matches!(self.archive.chat(&id), Ok(None))
                && matches!(self.archive.removal_point(&id), Ok(None))
            {
                let name = if name.trim().is_empty() {
                    fallback_name(&id)
                } else {
                    name
                };
                changed |= self.archive.ensure_chat(&id, &name).is_ok();
            }
        }
        if changed {
            self.emit_chats();
        }
    }

    pub(super) fn open_channel(&mut self, chat: ChatId) {
        if !self.privacy_ready
            || !self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|row| row.is_channel() && !row.left)
        {
            return;
        }
        self.emit_channel_reactions(&chat);
        let (Some(client), Some(jid)) = (self.client.clone(), Self::jid_of(&chat)) else {
            return;
        };
        if !self.channel_loaded.insert(chat.clone()) {
            return;
        }
        let commands = self.commands.clone();
        let session = self.star_session;
        let metadata_client = client.clone();
        let metadata_chat = chat.clone();
        let metadata_jid = jid.clone();
        let metadata_commands = commands.clone();
        tokio::spawn(async move {
            if let Ok(metadata) = metadata_client
                .newsletter()
                .get_metadata(&metadata_jid)
                .await
            {
                let _ = metadata_commands.send(Command::ChannelMetadata {
                    chat: metadata_chat,
                    session,
                    details: channel_details(&metadata),
                });
            }
        });
        tokio::spawn(async move {
            let newsletter = client.newsletter();
            let result = newsletter.get_messages(jid.clone(), 50, None).await.ok();
            let _ = commands.send(Command::ChannelPosts {
                chat,
                session,
                result,
            });
        });
    }

    pub(super) fn publish_channel(&mut self, chat: ChatId, update: ChannelUpdate) {
        let destination = Self::jid_of(&chat).filter(|jid| jid.is_newsletter());
        let can_open = self.privacy_ready
            && self
                .archive
                .chat(&chat)
                .ok()
                .flatten()
                .is_some_and(|row| row.is_channel() && !row.left && !row.locked);
        let (Some(client), Some(jid)) = (self.connected_client().filter(|_| can_open), destination)
        else {
            self.channel_published(chat, update, Err("This channel cannot publish updates."));
            return;
        };
        let session = self.star_session;
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let channel = client.newsletter();
            let result = async {
                let metadata = channel
                    .get_metadata(&jid)
                    .await
                    .map_err(|_| "Could not check channel permissions.")?;
                let details = channel_details(&metadata);
                let can_publish = details.can_publish && metadata.jid == jid;
                let _ = commands.send(Command::ChannelMetadata {
                    chat: chat.clone(),
                    session,
                    details,
                });
                if !can_publish {
                    return Err("Only channel admins can publish updates.");
                }
                match &update {
                    ChannelUpdate::Text(text) if !text.trim().is_empty() => client
                        .send_message(&jid, outgoing_text(text.trim().to_owned(), None, &[]))
                        .await
                        .map(Box::new)
                        .map_err(|_| "Could not publish the channel update."),
                    ChannelUpdate::Text(_) => Err("Enter a channel update."),
                    ChannelUpdate::Poll(draft) => {
                        let draft = draft
                            .validated()
                            .map_err(|_| "Could not publish the channel poll.")?;
                        let selectable = if draft.multiple {
                            draft.options.len() as u32
                        } else {
                            1
                        };
                        channel
                            .send_poll(&jid, &draft.question, &draft.options, selectable)
                            .await
                            .map(Box::new)
                            .map_err(|_| "Could not publish the channel poll.")
                    }
                }
            }
            .await;
            let _ = commands.send(Command::ChannelPublished {
                chat,
                session,
                update,
                result,
            });
        });
    }

    pub(super) fn channel_published(
        &mut self,
        chat: ChatId,
        update: ChannelUpdate,
        result: Result<Box<whatsapp_rust::SendResult>, &'static str>,
    ) {
        let error = match result {
            Ok(sent) => {
                if let Some(content) = classify(&sent.message) {
                    let row = Message {
                        id: sent.message_id.to_string(),
                        chat: chat.clone(),
                        sender: chat.clone(),
                        sender_name: None,
                        from_me: true,
                        timestamp: crate::util::now(),
                        content,
                        status: Delivery::Sent,
                        delivered_at: None,
                        read_at: None,
                        quoted: None,
                        reactions: Vec::new(),
                        history_order: None,
                        edited: false,
                        mentions: Vec::new(),
                        forwarded: false,
                        thumbnail: None,
                    };
                    self.store_message(row, Some(sent.message.encode_to_vec()), None);
                }
                None
            }
            Err(error) => Some(error),
        };
        match update {
            ChannelUpdate::Text(text) => {
                self.emit(Event::ChannelTextPublished { chat, text, error })
            }
            ChannelUpdate::Poll(_) => self.emit(Event::PollCreated {
                chat,
                error: error.map(str::to_owned),
            }),
        }
    }

    fn emit_channel_reactions(&self, chat: &str) {
        if let Ok(entries) = self.archive.channel_reactions(chat) {
            self.emit(Event::ChannelReactions {
                chat: chat.to_owned(),
                entries,
            });
        }
    }

    pub(super) fn channel_posts(
        &mut self,
        chat: ChatId,
        session: u64,
        result: Option<Vec<whatsapp_rust::NewsletterMessage>>,
    ) {
        if session != self.star_session {
            return;
        }
        let Some(posts) = result else {
            self.channel_loaded.remove(&chat);
            return;
        };
        if !self
            .archive
            .chat(&chat)
            .ok()
            .flatten()
            .is_some_and(|row| row.is_channel() && !row.left)
        {
            return;
        }
        let Some(jid) = Self::jid_of(&chat) else {
            return;
        };
        let post_ids: HashMap<_, _> = posts
            .iter()
            .filter_map(|post| Some((post.server_id, post.message_id.as_ref()?.to_string())))
            .collect();
        let mut changed = false;
        for post in posts {
            let Some(id) = post
                .message_id
                .as_ref()
                .map(ToString::to_string)
                .or_else(|| {
                    self.archive
                        .channel_post(&chat, post.server_id)
                        .ok()
                        .flatten()
                })
            else {
                continue;
            };
            let Ok(timestamp) = i64::try_from(post.timestamp) else {
                continue;
            };
            if self.predates_removal(&chat, timestamp) || self.message_was_removed(&chat, &id) {
                continue;
            }
            let existing = self.archive.message(&chat, &id).ok().flatten();
            if post.edit == whatsapp_rust::wacore::types::message::EditAttribute::AdminRevoke {
                if self
                    .archive
                    .set_content(&chat, &id, &Content::Revoked, false)
                    .unwrap_or(false)
                {
                    self.emit_message(&chat, &id);
                    changed = true;
                }
                continue;
            }
            if let Some(raw) = post.message.as_ref()
                && let Some(mut content) = classify(raw)
                && !existing
                    .as_ref()
                    .is_some_and(|old| matches!(old.content, Content::Revoked))
            {
                let base = message_envelope(raw);
                let quoted = question_quote(base, |server_id| {
                    self.archive
                        .channel_post(&chat, server_id)
                        .ok()
                        .flatten()
                        .or_else(|| post_ids.get(&server_id).cloned())
                })
                .or_else(|| self.quoted_of(base));
                let thumbnail = thumbnail_of(base);
                let edited =
                    post.edit == whatsapp_rust::wacore::types::message::EditAttribute::AdminEdit;
                if let Some(mut old) = existing {
                    let question_recovered = question_content(base).is_some()
                        && (matches!(old.content, Content::Unsupported { .. })
                            || (base.question_message.is_set() && old.content != content)
                            || quoted
                                .as_ref()
                                .is_some_and(|quote| old.quoted.as_ref() != Some(quote)));
                    if !old.edited && (edited || question_recovered) {
                        content.keep_local_paths(&old.content);
                        old.content = content;
                        old.quoted = quoted.or(old.quoted);
                        old.thumbnail = thumbnail.or(old.thumbnail);
                        old.edited = edited;
                        if self
                            .archive
                            .insert_message(&old, Some(&raw.encode_to_vec()))
                            .is_ok()
                        {
                            self.emit_message(&chat, &id);
                            changed = true;
                        }
                    }
                } else {
                    let row = Message {
                        id: id.clone(),
                        chat: chat.clone(),
                        sender: chat.clone(),
                        sender_name: None,
                        from_me: post.is_sender,
                        timestamp,
                        content,
                        status: if post.is_sender {
                            Delivery::Sent
                        } else {
                            Delivery::None
                        },
                        delivered_at: None,
                        read_at: None,
                        quoted,
                        reactions: Vec::new(),
                        history_order: None,
                        edited,
                        mentions: Vec::new(),
                        forwarded: false,
                        thumbnail,
                    };
                    if self
                        .archive
                        .insert_message(&row, Some(&raw.encode_to_vec()))
                        .is_ok()
                    {
                        let _ = self.archive.touch_activity(&chat, timestamp);
                        self.emit_message(&chat, &id);
                        changed = true;
                    }
                }
            }
            if matches!(self.archive.message(&chat, &id), Ok(Some(_))) {
                let _ = self.archive.index_channel_post(&chat, &id, post.server_id);
                let counts: Vec<_> = post
                    .reactions
                    .into_iter()
                    .filter(|item| item.count > 0)
                    .map(|item| ChannelReaction {
                        emoji: item.code,
                        count: item.count,
                    })
                    .collect();
                let _ = self.archive.set_channel_reactions(&chat, &id, &counts);
            }
        }
        if changed {
            self.emit_chat(&chat);
            self.send_page(&chat, None);
        }
        self.emit_channel_reactions(&chat);
        if let Some(client) = self.client.clone() {
            tokio::spawn(async move {
                let _ = client.newsletter().subscribe_live_updates(jid).await;
            });
        }
    }

    pub(super) fn channel_live_update(&self, update: &wa_events::NewsletterLiveUpdate) {
        let chat = update.newsletter_jid.to_non_ad_string();
        for item in &update.messages {
            if let Ok(Some(id)) = self.archive.channel_post(&chat, item.server_id) {
                let counts: Vec<_> = item
                    .reactions
                    .iter()
                    .filter(|item| item.count > 0)
                    .map(|item| ChannelReaction {
                        emoji: item.code.clone(),
                        count: item.count,
                    })
                    .collect();
                let _ = self.archive.set_channel_reactions(&chat, &id, &counts);
            }
        }
        self.emit_channel_reactions(&chat);
    }

    pub(super) fn react_channel(
        &self,
        client: Arc<Client>,
        jid: Jid,
        chat: ChatId,
        id: String,
        emoji: String,
    ) {
        if !self
            .archive
            .chat(&chat)
            .ok()
            .flatten()
            .is_some_and(|row| !row.left)
        {
            return;
        }
        let Ok(Some(server_id)) = self.archive.channel_server_id(&chat, &id) else {
            self.emit(Event::Error(
                crate::i18n::gettext(self.locale, "This channel post cannot be reacted to yet")
                    .into_owned(),
            ));
            return;
        };
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let result = client
                .newsletter()
                .send_reaction_raw(&jid, server_id, &emoji)
                .await
                .is_ok();
            let _ = commands.send(Command::ChannelReacted {
                chat,
                id,
                emoji,
                session,
                result,
            });
        });
    }

    pub(super) fn channel_reacted(&self, chat: &str, id: &str, emoji: &str, result: bool) {
        if result {
            if let Ok(Some(message)) = self.archive.set_reaction(chat, id, &self.me(), true, emoji)
            {
                self.emit(Event::MessageUpdated(Box::new(message)));
            }
        } else {
            self.emit(Event::Error(
                crate::i18n::gettext(self.locale, "Could not send the channel reaction")
                    .into_owned(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_admin_reply_recovers_its_prompt_response_and_image_from_archive() {
        let mut question = wa::Message::default();
        question.conversation = Some("What should we publish next?".into());
        let mut wrapped_question = wa::message::FutureProofMessage::default();
        wrapped_question.message = MessageField::some(question.clone());
        let mut prompt = wa::Message::default();
        prompt.question_message = MessageField::some(wrapped_question);
        let mut response = wa::message::QuestionResponseMessage::default();
        response.text = Some("A guide with photographs".into());
        let mut response_message = wa::Message::default();
        response_message.question_response_message = MessageField::some(response);
        let mut context = wa::ContextInfo::default();
        let mut quote = wa::context_info::QuestionReplyQuotedMessage::default();
        quote.server_question_id = Some(17);
        quote.quoted_question = MessageField::some(question);
        quote.quoted_response = MessageField::some(response_message);
        context.question_reply_quoted_message = MessageField::some(quote);
        let mut image = wa::message::ImageMessage::default();
        image.caption = Some("The first photo".into());
        image.jpeg_thumbnail = Some(vec![0xff, 0xd8]);
        image.context_info = MessageField::some(context);
        let mut inner = wa::Message::default();
        inner.image_message = MessageField::some(image);
        let mut wrapped = wa::message::FutureProofMessage::default();
        wrapped.message = MessageField::some(inner);
        let mut reply = wa::Message::default();
        reply.question_reply_message = MessageField::some(wrapped);

        let (mut worker, _, _, _) = super::super::receipt_tests::worker();
        let chat = "123@newsletter";
        worker.archive.ensure_chat(chat, "Fixture").unwrap();
        worker
            .archive
            .index_channel_post(chat, "question", 17)
            .unwrap();
        let mut prompt_row = crate::archive::tests::message(chat, "question", 200, false);
        prompt_row.content = Content::text("What should we publish next?");
        worker
            .archive
            .insert_message(&prompt_row, Some(&prompt.encode_to_vec()))
            .unwrap();
        let row = crate::archive::tests::message(chat, "reply", 300, false);
        let raw = reply.encode_to_vec();
        worker.archive.insert_message(&row, Some(&raw)).unwrap();
        worker.archive.set_meta("channel_questions", "2").unwrap();
        worker.backfill_channel_questions();

        let prompt = worker.archive.message(chat, "question").unwrap().unwrap();
        assert_eq!(
            prompt.content,
            Content::channel_question("What should we publish next?".into()),
        );
        let row = worker.archive.message(chat, "reply").unwrap().unwrap();
        assert!(
            matches!(row.content, Content::Image { caption: Some(text), .. } if text == "The first photo")
        );
        assert_eq!(row.thumbnail, Some(vec![0xff, 0xd8]));
        let quote = row.quoted.unwrap();
        assert_eq!(quote.id, "question");
        assert_eq!(quote.summary, "A guide with photographs");
        assert_eq!(
            quote.sender_name.as_deref(),
            Some("What should we publish next?")
        );
        assert_eq!(worker.archive.raw(chat, "reply").unwrap(), Some(raw));
    }

    #[test]
    fn newsletter_questions_and_responses_show_their_text() {
        let mut inner = wa::Message::default();
        inner.conversation = Some("What should we publish next?".into());
        let mut question = wa::message::FutureProofMessage::default();
        question.message = MessageField::some(inner);
        let mut response = wa::message::QuestionResponseMessage::default();
        response.text = Some("A guide to the app".into());

        for (message, expected, can_open) in [
            (
                {
                    let mut message = wa::Message::default();
                    message.question_message = MessageField::some(question.clone());
                    message
                },
                "What should we publish next?",
                true,
            ),
            (
                {
                    let mut message = wa::Message::default();
                    message.question_reply_message = MessageField::some(question);
                    message
                },
                "What should we publish next?",
                false,
            ),
            (
                {
                    let mut message = wa::Message::default();
                    message.question_response_message = MessageField::some(response);
                    message
                },
                "A guide to the app",
                false,
            ),
        ] {
            let raw = wa::Message::decode_from_slice(&message.encode_to_vec()).unwrap();
            let content = classify(&raw).unwrap();
            assert_eq!(content.summary(), expected);
            assert_eq!(
                matches!(content, Content::Interactive { card: Some(card), .. }
                    if card.buttons[0].action == crate::model::InteractiveAction::OpenChannelQuestion),
                can_open,
            );
        }
    }

    #[test]
    fn channel_question_link_uses_the_server_post_id_and_valid_invite() {
        let code = "0029AbCdEf";
        assert_eq!(
            channel_update_url(code, Some(7)).as_deref(),
            Some("https://www.whatsapp.com/channel/0029AbCdEf/7"),
        );
        assert_eq!(
            channel_update_url(code, None).as_deref(),
            Some("https://www.whatsapp.com/channel/0029AbCdEf"),
        );
        assert!(channel_update_url("abc?redirect=other", Some(7)).is_none());
        assert!(channel_update_url("", Some(7)).is_none());
    }

    #[test]
    fn newsletter_is_a_read_only_channel_with_normal_media_content() {
        let chat = Chat::new("123@newsletter".into(), "Fixture".into());
        assert!(chat.is_channel());
        assert!(!chat.can_send());
        assert!(crate::model::ChatFilter::Channels.matches(&chat));
        assert!(!crate::model::ChatFilter::All.matches(&chat));
        let mut message = wa::Message::default();
        message.image_message = MessageField::some(wa::message::ImageMessage::default());
        assert!(matches!(classify(&message), Some(Content::Image { .. })));
    }
}
