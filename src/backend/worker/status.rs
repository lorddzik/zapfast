use super::*;
use crate::archive::ArchivedStatus;
use crate::model::{
    MediaState, StatusAudience, StatusChannel, StatusKey, StatusPost, StatusPrivacy, StatusReply,
};
use whatsapp_rust::wacore::proto_helpers::build_quote_context_with_info;
use whatsapp_rust::{StatusPrivacySetting, StatusSendOptions};

use crate::model::STATUS_LIFETIME as LIFETIME;

#[derive(Default)]
pub(super) struct Store {
    rows: HashMap<StatusKey, Stored>,
    revoked: HashMap<StatusKey, i64>,
    pending_views: HashMap<StatusKey, i64>,
}

struct Stored {
    post: StatusPost,
    author: Jid,
    raw: wa::Message,
}

impl Drop for Stored {
    fn drop(&mut self) {
        if let Some(path) = self
            .post
            .content
            .media()
            .and_then(|media| media.path.as_ref())
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) struct HistoryPost {
    id: String,
    author: Option<Jid>,
    own: bool,
    seen: bool,
    timestamp: i64,
    raw: wa::Message,
}

pub(super) fn from_web(info: &wa::WebMessageInfo) -> Option<HistoryPost> {
    let key = info.key.as_option()?;
    if key
        .remote_jid
        .as_deref()
        .is_some_and(|chat| chat != "status@broadcast")
    {
        return None;
    }
    let id = key.id.as_ref().filter(|id| !id.is_empty())?.clone();
    let author = [info.participant.as_deref(), key.participant.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(|jid| jid.parse::<Jid>().ok())
        .find(|jid| jid.is_pn() || jid.is_lid());
    use wa::web_message_info::Status;
    Some(HistoryPost {
        id,
        author,
        own: key.from_me.unwrap_or(false),
        seen: info
            .status_already_viewed
            .unwrap_or(matches!(info.status, Some(Status::READ | Status::PLAYED))),
        timestamp: i64::try_from(info.message_timestamp?).ok()?,
        raw: info.message.as_option()?.clone(),
    })
}

fn viewable(message: &wa::Message) -> Option<(Content, Option<u32>)> {
    let content = classify(message)?;
    let color = message
        .base_message()
        .extended_text_message
        .as_option()
        .and_then(|text| text.background_argb);
    matches!(
        content,
        Content::Text { .. }
            | Content::Image { .. }
            | Content::Video { .. }
            | Content::Audio { .. }
    )
    .then_some((content, color))
}

fn status_channel(message: &wa::Message) -> Option<StatusChannel> {
    fn source(jid: Option<&str>, id: Option<i32>) -> Option<StatusChannel> {
        let jid = jid?.parse::<Jid>().ok()?;
        jid.is_newsletter().then(|| StatusChannel {
            id: jid.to_non_ad_string(),
            server_id: id.filter(|id| *id > 0).map(|id| id as u64),
        })
    }

    fn forwarded(info: &wa::context_info::ForwardedNewsletterMessageInfo) -> Option<StatusChannel> {
        source(info.newsletter_jid.as_deref(), info.server_message_id)
    }

    let base = message.base_message();
    if let Some(context) = context_of(base) {
        let reshare = context.status_attributions.iter().find_map(|attribution| {
            let wa::status_attribution::AttributionData::StatusReshare(reshare) =
                attribution.attribution_data.as_ref()?
            else {
                return None;
            };
            let metadata = reshare.metadata.as_option()?;
            source(metadata.channel_jid.as_deref(), metadata.channel_message_id)
        });
        if let Some(channel) = reshare.or_else(|| {
            context
                .forwarded_newsletter_message_info
                .as_option()
                .and_then(forwarded)
        }) {
            return Some(channel);
        }
    }
    let image = base.image_message.as_option();
    let video = base
        .video_message
        .as_option()
        .or(base.ptv_message.as_option());
    image
        .into_iter()
        .flat_map(|image| {
            image
                .interactive_annotations
                .iter()
                .chain(&image.annotations)
        })
        .chain(video.into_iter().flat_map(|video| {
            video
                .interactive_annotations
                .iter()
                .chain(&video.annotations)
        }))
        .find_map(|annotation| match annotation.action.as_ref()? {
            wa::interactive_annotation::Action::Newsletter(info) => forwarded(info),
            _ => None,
        })
}

fn status_can_repost(message: &wa::Message, content: &Content) -> bool {
    matches!(
        content,
        Content::Text { .. } | Content::Image { .. } | Content::Video { .. }
    ) && context_of(message.base_message())
        .and_then(|context| context.feature_eligibilities.as_option())
        .is_some_and(|features| features.can_be_reshared == Some(true))
}

fn image_has_catalog_music(message: &wa::Message) -> bool {
    let Some(image) = message.base_message().image_message.as_option() else {
        return false;
    };
    image.context_info.as_option().is_some_and(|ctx| {
        ctx.status_attributions.iter().any(|item| {
            matches!(
                item.attribution_data,
                Some(wa::status_attribution::AttributionData::Music(_))
            )
        })
    }) || image
        .interactive_annotations
        .iter()
        .chain(&image.annotations)
        .any(|item| {
            item.embedded_content.as_option().is_some_and(|content| {
                matches!(
                    content.content,
                    Some(wa::embedded_content::Content::EmbeddedMusic(_))
                )
            })
        })
}

fn expired(timestamp: i64, now: i64) -> bool {
    timestamp <= now.saturating_sub(LIFETIME)
}

type Privacy = wa::sync_action_value::StatusPrivacyAction;
use wa::sync_action_value::status_privacy_action::StatusDistributionMode as Mode;

fn audience_mode(action: &Privacy) -> StatusAudience {
    let mode = action.mode.or(match action.modes.as_slice() {
        [mode] => Some(*mode),
        _ => None,
    });
    if action.modes.iter().any(|item| Some(*item) != mode) {
        return StatusAudience::Other;
    }
    match mode.and_then(|mode| mode.as_known()) {
        Some(Mode::CONTACTS) => StatusAudience::Contacts,
        Some(Mode::DENY_LIST) => StatusAudience::ExcludedContacts,
        Some(Mode::ALLOW_LIST) => StatusAudience::SelectedContacts,
        _ => StatusAudience::Other,
    }
}

fn edited_privacy(
    current: &Privacy,
    audience: StatusAudience,
    recipients: Vec<String>,
) -> Option<Privacy> {
    let mode = match audience {
        StatusAudience::Contacts if recipients.is_empty() => Mode::CONTACTS,
        StatusAudience::ExcludedContacts => Mode::DENY_LIST,
        StatusAudience::SelectedContacts if !recipients.is_empty() => Mode::ALLOW_LIST,
        _ => return None,
    };
    if audience_mode(current) == StatusAudience::Other {
        return None;
    }
    let mut action = current.clone();
    action.mode = Some(mode.into());
    if !action.modes.is_empty() {
        action.modes = vec![mode.into()];
    }
    action.user_jid = recipients;
    Some(action)
}

// An explicit allowlist is actionable without an authoritative address-book snapshot.
fn explicit_audience(action: &Privacy) -> Option<Vec<Jid>> {
    use wa::sync_action_value::status_privacy_action::StatusDistributionMode;
    if action.mode != Some(StatusDistributionMode::ALLOW_LIST.into())
        || action
            .modes
            .iter()
            .any(|mode| *mode != StatusDistributionMode::ALLOW_LIST)
        || action.share_to_fb.unwrap_or(false)
        || action.share_to_ig.unwrap_or(false)
    {
        return None;
    }
    let mut ids = HashSet::new();
    let mut recipients = Vec::new();
    for recipient in &action.user_jid {
        let jid: Jid = recipient.parse().ok()?;
        if !jid.is_pn() && !jid.is_lid() {
            return None;
        }
        if ids.insert(jid.to_non_ad_string()) {
            recipients.push(jid.with_device(0));
        }
    }
    (!recipients.is_empty()).then_some(recipients)
}

impl Worker {
    pub(super) fn restore_statuses(&mut self) {
        let cutoff = crate::util::now().saturating_sub(LIFETIME);
        if let Err(error) = self.archive.purge_statuses(cutoff) {
            log::warn!("could not expire archived status updates: {error}");
        }
        let rows = match self.archive.active_statuses(cutoff) {
            Ok(rows) => rows,
            Err(error) => {
                log::warn!("could not load archived status updates: {error}");
                return;
            }
        };

        for row in rows.iter().filter(|row| row.raw.is_none()) {
            let key = StatusKey {
                sender: self.canonical_str(&row.author),
                id: row.id.clone(),
            };
            self.statuses.revoked.insert(key, row.timestamp);
        }
        for row in rows {
            let Some(raw) = row
                .raw
                .and_then(|raw| wa::Message::decode_from_slice(&raw).ok())
            else {
                continue;
            };
            let Some(author) = Self::jid_of(&row.author) else {
                continue;
            };
            let key = StatusKey {
                sender: self.canonical(&author),
                id: row.id,
            };
            if self.statuses.revoked.contains_key(&key) {
                continue;
            }
            if let Some(stored) = self.statuses.rows.get_mut(&key) {
                stored.post.seen |= row.seen;
            } else if let Some((content, color)) = viewable(&raw) {
                let post = StatusPost {
                    key: key.clone(),
                    timestamp: row.timestamp,
                    own: row.own,
                    seen: row.seen,
                    color,
                    catalog_music: image_has_catalog_music(&raw),
                    channel: status_channel(&raw),
                    can_repost: !row.own && status_can_repost(&raw, &content),
                    thumbnail: thumbnail_of(raw.base_message()).map(Arc::from),
                    content,
                };
                self.statuses.rows.insert(key, Stored { post, author, raw });
            }
        }
        self.emit_statuses();
    }

    pub(super) fn status_accessible(&self, sender: &str) -> bool {
        let canonical = self.canonical_str(sender);
        self.privacy_ready
            && !self.blocklist.contains(sender)
            && !self.blocklist.contains(&canonical)
            && self
                .archive
                .chat(&canonical)
                .is_ok_and(|chat| chat.is_none_or(|chat| !chat.locked))
    }

    pub(super) fn emit_statuses(&self) {
        self.emit(Event::Statuses(
            self.statuses
                .rows
                .values()
                .filter(|row| self.status_accessible(&row.post.key.sender))
                .map(|row| row.post.clone())
                .collect(),
        ));
        self.emit_status_audience();
    }

    fn status_privacy(&self, action: &Privacy) -> StatusPrivacy {
        let mut members: Vec<_> = action
            .user_jid
            .iter()
            .map(|jid| self.canonical_str(jid))
            .collect();
        members.sort_unstable();
        members.dedup();
        StatusPrivacy {
            audience: audience_mode(action),
            members,
            facebook: action.share_to_fb,
            instagram: action.share_to_ig,
        }
    }

    pub(super) fn emit_status_audience(&self) {
        let snapshot = self
            .client
            .as_ref()
            .filter(|_| self.privacy_ready)
            .and_then(|client| client.status().audience());
        let can_post = snapshot.as_deref().and_then(explicit_audience).is_some();
        let privacy = snapshot
            .as_deref()
            .map(|action| self.status_privacy(action));
        self.emit(Event::StatusAudience { can_post, privacy });
    }

    pub(super) fn save_status_privacy(
        &self,
        baseline: StatusPrivacy,
        audience: StatusAudience,
        members: Vec<ChatId>,
    ) {
        let fail = |reason| self.emit(Event::StatusPrivacySaved(Err(reason)));
        let Some(client) = self.client.clone().filter(|_| self.privacy_ready) else {
            fail("Connect to WhatsApp to edit status privacy");
            return;
        };
        let Some(current) = client.status().audience() else {
            fail("Status audience is unavailable");
            return;
        };
        if self.status_privacy(&current) != baseline {
            fail("Status privacy changed. Reopen the editor to try again.");
            return;
        }

        let mut recipients = Vec::new();
        let mut dedup = HashSet::new();
        for member in members {
            let known = current
                .user_jid
                .iter()
                .find(|jid| self.canonical_str(jid) == member);
            let Some(jid) = Self::jid_of(known.unwrap_or(&member))
                .filter(|jid| (jid.is_pn() || jid.is_lid()) && !self.is_me(&self.canonical(jid)))
            else {
                fail("The status audience contains an invalid contact");
                return;
            };
            if dedup.insert(self.canonical(&jid)) {
                recipients.push(jid.to_non_ad_string());
            }
        }
        let Some(privacy) = edited_privacy(&current, audience, recipients) else {
            fail("This status audience cannot be saved");
            return;
        };
        let mut value = wa::SyncActionValue::default();
        value.timestamp = Some(jiff::Timestamp::now().as_millisecond());
        value.status_privacy = MessageField::some(privacy);

        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let result = if client.status().audience().as_deref() == Some(current.as_ref()) {
                client
                    .send_app_state_action(&whatsapp_rust::schemas::STATUS_PRIVACY, &[], &value)
                    .await
                    .map_err(|_| "Could not save status privacy")
            } else {
                Err("Status privacy changed. Reopen the editor to try again.")
            };
            let _ = commands.send(Command::StatusPrivacySaved { session, result });
        });
    }

    pub(super) fn ingest_status(&mut self, message: &wa::Message, info: &MessageInfo) {
        if self.file_status(
            info.id.to_string(),
            info.source.sender.clone(),
            info.source.is_from_me,
            false,
            info.timestamp.as_secs(),
            message.clone(),
        ) {
            self.emit_statuses();
        }
    }

    pub(super) fn file_status_history(&mut self, posts: Vec<HistoryPost>) {
        let own_jid = || {
            self.me_lid
                .as_deref()
                .or(self.me_pn.as_deref())
                .and_then(Self::jid_of)
        };
        let me = own_jid();
        let mut changed = false;
        for post in posts {
            let author = post
                .author
                .or_else(|| post.own.then(|| me.clone()).flatten());
            if let Some(author) = author {
                changed |= self.file_status(
                    post.id,
                    author,
                    post.own,
                    post.seen,
                    post.timestamp,
                    post.raw,
                );
            }
        }
        if changed {
            self.emit_statuses();
        }
    }

    fn file_status(
        &mut self,
        id: String,
        author: Jid,
        own: bool,
        seen: bool,
        timestamp: i64,
        raw: wa::Message,
    ) -> bool {
        let now = crate::util::now();
        if expired(timestamp, now) || id.is_empty() || (!author.is_pn() && !author.is_lid()) {
            return false;
        }
        let sender = self.canonical(&author);
        if self.blocklist.contains(&sender) {
            return false;
        }
        let key = StatusKey { sender, id };
        if let Some(protocol) = raw.base_message().protocol_message.as_option()
            && protocol.r#type == Some(wa::message::protocol_message::Type::REVOKE)
            && let Some(target) = protocol.key.as_option().and_then(|key| key.id.as_ref())
        {
            let target = StatusKey {
                sender: key.sender,
                id: target.clone(),
            };
            self.statuses.revoked.insert(target.clone(), now);
            let removed = self.statuses.rows.remove(&target);
            let wire = author.to_non_ad_string();
            if let Err(error) = self.archive.revoke_status(&wire, &target.id, now) {
                log::warn!("could not archive the status removal: {error}");
            }
            if let Some(old) = removed.as_ref().map(|row| row.author.to_non_ad_string())
                && old != wire
                && let Err(error) = self.archive.revoke_status(&old, &target.id, now)
            {
                log::warn!("could not archive the status removal: {error}");
            }
            return removed.is_some();
        }
        if self.statuses.revoked.contains_key(&key) {
            return false;
        }
        if let Some(stored) = self.statuses.rows.get_mut(&key) {
            let changed = seen && !stored.post.seen;
            stored.post.seen |= seen;
            if changed
                && let Err(error) = self
                    .archive
                    .mark_status_seen(&stored.author.to_non_ad_string(), &key.id)
            {
                log::warn!("could not archive the viewed status: {error}");
            }
            return changed;
        }
        let Some((content, color)) = viewable(&raw) else {
            return false;
        };
        // During the offline drain, the phone's receipt can arrive before its post.
        let seen_on_phone = self
            .statuses
            .pending_views
            .iter()
            .find(|(pending, at)| {
                pending.id == key.id
                    && !expired(**at, now)
                    && self.canonical_str(&pending.sender) == key.sender
            })
            .map(|(pending, _)| pending.clone());
        if let Some(pending) = &seen_on_phone {
            self.statuses.pending_views.remove(pending);
        }
        let post = StatusPost {
            key: key.clone(),
            timestamp,
            own,
            seen: seen || own || seen_on_phone.is_some(),
            color,
            catalog_music: image_has_catalog_music(&raw),
            channel: status_channel(&raw),
            can_repost: !own && status_can_repost(&raw, &content),
            thumbnail: thumbnail_of(raw.base_message()).map(Arc::from),
            content,
        };
        let saved = ArchivedStatus {
            author: author.to_non_ad_string(),
            id: key.id.clone(),
            timestamp,
            own,
            seen: post.seen,
            raw: Some(raw.encode_to_vec()),
        };
        if let Err(error) = self.archive.save_status(&saved) {
            log::warn!("could not archive the status update: {error}");
        }
        self.statuses.rows.insert(key, Stored { post, author, raw });
        true
    }

    pub(super) fn expire_statuses(&mut self) {
        let now = crate::util::now();
        let before = self.statuses.rows.len();
        let blocklist = &self.blocklist;
        self.statuses.rows.retain(|key, row| {
            !expired(row.post.timestamp, now) && !blocklist.contains(&key.sender)
        });
        let revoked_before = self.statuses.revoked.len();
        self.statuses.revoked.retain(|_, at| !expired(*at, now));
        self.statuses
            .pending_views
            .retain(|_, at| !expired(*at, now));
        if (before != self.statuses.rows.len() || revoked_before != self.statuses.revoked.len())
            && let Err(error) = self.archive.purge_statuses(now.saturating_sub(LIFETIME))
        {
            log::warn!("could not expire archived status updates: {error}");
        }
        if before != self.statuses.rows.len() {
            self.emit_statuses();
        }
    }

    pub(super) fn sync_status_views(&mut self, receipt: &wa_events::Receipt) {
        let now = crate::util::now();
        let at = receipt.timestamp.as_secs();
        if !receipt.source.is_from_me
            || !matches!(
                receipt.r#type,
                ReceiptType::ReadSelf | ReceiptType::PlayedSelf
            )
            || expired(at, now)
        {
            return;
        }
        let author = receipt.source.recipient.as_ref();
        let sender = author.map(|author| self.canonical(author));
        let mut changed = false;
        for id in &receipt.message_ids {
            let matching: Vec<_> = self
                .statuses
                .rows
                .iter()
                .filter(|(key, row)| {
                    key.id == id.as_str()
                        && !expired(row.post.timestamp, now)
                        && sender
                            .as_ref()
                            .is_none_or(|sender| self.canonical(&row.author) == *sender)
                })
                .map(|(key, _)| key.clone())
                .collect();
            if matching.is_empty()
                && let Some(author) = author
            {
                self.statuses.pending_views.insert(
                    StatusKey {
                        sender: author.to_non_ad_string(),
                        id: id.to_string(),
                    },
                    at,
                );
                continue;
            }
            // Aggregate receipts omit the author, so their id must identify one post.
            if sender.is_some() || matching.len() == 1 {
                for key in matching {
                    changed |= self.mark_status_viewed(&key).is_some();
                }
            }
        }
        if changed {
            self.emit_statuses();
        }
    }

    pub(super) fn view_status(&mut self, key: StatusKey, receipts: bool) {
        if !self.status_accessible(&key.sender) {
            return;
        }
        let Some(author) = self.mark_status_viewed(&key) else {
            return;
        };
        self.emit_statuses();
        if receipts && let Some(client) = self.client.clone() {
            tokio::spawn(async move {
                let _ = client
                    .mark_as_read(&Jid::status_broadcast(), Some(&author), &[key.id.as_str()])
                    .await;
            });
        }
    }

    fn mark_status_viewed(&mut self, key: &StatusKey) -> Option<Jid> {
        let row = self.statuses.rows.get_mut(key)?;
        if row.post.seen || expired(row.post.timestamp, crate::util::now()) {
            return None;
        }
        row.post.seen = true;
        let author = row.author.clone();
        if let Err(error) = self
            .archive
            .mark_status_seen(&author.to_non_ad_string(), &key.id)
        {
            log::warn!("could not archive the viewed status: {error}");
        }
        Some(author)
    }

    pub(super) fn open_status_channel(&self, key: StatusKey) {
        let unavailable = || {
            self.emit(Event::StatusChannelLink {
                key: key.clone(),
                result: Err("Could not open the source channel"),
            });
        };
        if !self.status_accessible(&key.sender) {
            unavailable();
            return;
        }
        let Some(channel) = self
            .statuses
            .rows
            .get(&key)
            .filter(|row| !expired(row.post.timestamp, crate::util::now()))
            .and_then(|row| row.post.channel.as_ref())
        else {
            unavailable();
            return;
        };
        let (Some(client), Some(jid)) = (self.client.clone(), Self::jid_of(&channel.id)) else {
            self.emit(Event::StatusChannelLink {
                key,
                result: Err("Connect to WhatsApp to open the channel"),
            });
            return;
        };
        let server_id = channel.server_id;
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let newsletter = client.newsletter();
            let result =
                tokio::time::timeout(Duration::from_secs(8), newsletter.get_metadata(&jid))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .and_then(|metadata| {
                        channels::channel_update_url(metadata.invite_code.as_deref()?, server_id)
                    })
                    .ok_or("Could not open the source channel");
            let _ = commands.send(Command::StatusChannelResolved {
                key,
                session,
                result,
            });
        });
    }

    pub(super) fn download_status(&mut self, key: StatusKey) {
        if !self.status_accessible(&key.sender) {
            return;
        }
        let (Some(client), Some(row)) = (self.client.clone(), self.statuses.rows.get_mut(&key))
        else {
            return;
        };
        if expired(row.post.timestamp, crate::util::now()) {
            return;
        }
        let needs_poster =
            row.post.thumbnail.is_none() && matches!(row.post.content, Content::Video { .. });
        let Some(media) = row.post.content.media_mut() else {
            return;
        };
        if media.path.as_ref().is_some_and(|path| path.is_file())
            || matches!(media.state, MediaState::Downloading)
        {
            return;
        }
        media.path = None;
        let base = row.raw.base_message();
        let media_proto: Option<Box<dyn Downloadable>> =
            if let Some(image) = base.image_message.as_option() {
                Some(Box::new(image.clone()))
            } else if let Some(video) = base
                .video_message
                .as_option()
                .or(base.ptv_message.as_option())
            {
                Some(Box::new(video.clone()))
            } else {
                base.audio_message
                    .as_option()
                    .map(|audio| Box::new(audio.clone()) as Box<dyn Downloadable>)
            };
        let Some(media_proto) = media_proto else {
            return;
        };
        let size = media_proto.file_length();
        let dir = self.dirs.media_cache_dir().join("status");
        let path = media_path(
            &dir,
            &key.sender,
            &format!("{}-{}", key.id, rand::random::<u64>()),
            &media.mime,
            None,
        );
        media.state = MediaState::Downloading;
        self.emit_statuses();
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let result = with_attachment_deadline(
                attachment_deadline(size),
                download_attachment(
                    &client,
                    &*media_proto,
                    &dir,
                    &path,
                    ATTACHMENT_DOWNLOAD_LIMIT,
                ),
            )
            .await
            .map_err(|_| "Could not download this status".to_owned());
            let thumbnail = if needs_poster && let Ok(path) = &result {
                let path = path.clone();
                tokio::task::spawn_blocking(move || {
                    let bytes = std::fs::read(path).ok()?;
                    let picture = crate::animation::poster(&bytes)?.picture?;
                    thumbnail_jpeg(&image::DynamicImage::ImageRgb8(picture))
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            if let Err(error) = commands.send(Command::StatusDownloaded {
                key,
                session,
                result,
                thumbnail,
            }) && let Command::StatusDownloaded {
                result: Ok(path), ..
            } = error.0
            {
                let _ = std::fs::remove_file(path);
            }
        });
    }

    pub(super) fn status_downloaded(
        &mut self,
        key: StatusKey,
        session: u64,
        result: Result<PathBuf, String>,
        thumbnail: Option<Vec<u8>>,
    ) {
        let post = (session == self.star_session && self.status_accessible(&key.sender))
            .then(|| self.statuses.rows.get_mut(&key))
            .flatten()
            .filter(|row| !expired(row.post.timestamp, crate::util::now()))
            .map(|row| &mut row.post);
        if let Some(post) = post
            && let Some(media) = post.content.media_mut()
        {
            match result {
                Ok(path) => {
                    media.path = Some(path);
                    media.state = MediaState::Idle;
                    if let Some(thumbnail) = thumbnail {
                        post.thumbnail = Some(Arc::from(thumbnail));
                    }
                }
                Err(error) => media.state = MediaState::Failed(error),
            }
            self.emit_statuses();
        } else if let Ok(path) = result {
            let _ = std::fs::remove_file(path);
        }
    }

    pub(super) fn react_status(&self, key: StatusKey, emoji: String) {
        let fail = || {
            self.emit(Event::StatusReacted {
                key: key.clone(),
                result: Err("Could not send the status reaction"),
            })
        };
        if !self.status_accessible(&key.sender)
            || (!emoji.is_empty() && crate::emoji::lookup(&emoji).is_none())
        {
            fail();
            return;
        }
        let Some(row) = self
            .statuses
            .rows
            .get(&key)
            .filter(|row| !row.post.own && !expired(row.post.timestamp, crate::util::now()))
        else {
            fail();
            return;
        };
        if context_of(row.raw.base_message())
            .and_then(|context| context.feature_eligibilities.as_option())
            .is_some_and(|features| features.cannot_be_reacted_to == Some(true))
        {
            fail();
            return;
        }
        let Some(client) = self.client.clone() else {
            fail();
            return;
        };
        let author = row.author.clone();
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let chat = Jid::status_broadcast();
            let target = whatsapp_rust::MessageId::new(&key.id)
                .and_then(|id| whatsapp_rust::MessageRef::new(&chat, id, Some(&author), false));
            let result = match target {
                Ok(target) if client.send_reaction(&target, &emoji).await.is_ok() => Ok(emoji),
                _ => Err("Could not send the status reaction"),
            };
            let _ = commands.send(Command::StatusReactionSent {
                key,
                session,
                result,
            });
        });
    }

    pub(super) fn reply_status(&self, key: StatusKey, reply: StatusReply) {
        if matches!(&reply, StatusReply::Text(text) if text.trim().is_empty())
            || !self.status_accessible(&key.sender)
            || !self.destination_writable(&key.sender)
        {
            self.emit(Event::StatusSent(Err("Could not reply to this status")));
            return;
        }
        let (Some(client), Some(row), Some(target)) = (
            self.client.clone(),
            self.statuses.rows.get(&key),
            Self::jid_of(&key.sender),
        ) else {
            self.emit(Event::StatusSent(Err("This status is unavailable")));
            return;
        };
        if row.post.own || expired(row.post.timestamp, crate::util::now()) {
            self.emit(Event::StatusSent(Err("This status is unavailable")));
            return;
        }
        let context = build_quote_context_with_info(
            &key.id,
            &row.author,
            &Jid::status_broadcast(),
            &target,
            &row.raw,
        );
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let result = async {
                let mut message = match reply {
                    StatusReply::Text(text) => {
                        let mut message = wa::Message::default();
                        let mut body = wa::message::ExtendedTextMessage::default();
                        body.text = Some(text);
                        message.extended_text_message = MessageField::some(body);
                        message
                    }
                    StatusReply::Sticker(path) => {
                        let bytes = tokio::fs::read(path)
                            .await
                            .map_err(|_| "Could not open the sticker")?;
                        prepare_sticker(&client, bytes)
                            .await
                            .map_err(|_| "Could not upload the sticker")?
                            .message
                    }
                };
                if !message.set_context_info(context) {
                    return Err("Could not quote this status");
                }
                let reply = client
                    .send_message(target, message.clone())
                    .await
                    .map_err(|_| "Could not reply to this status")?;
                let _ = commands.send(Command::StatusReplied {
                    session,
                    chat: key.sender,
                    id: reply.stanza_id().to_string(),
                    raw: Box::new(message),
                });
                Ok(())
            }
            .await;
            let _ = commands.send(Command::StatusSent { session, result });
        });
    }

    pub(super) fn status_replied(&mut self, chat: ChatId, id: String, raw: wa::Message) {
        let Some(content) = classify(&raw) else {
            return;
        };
        let row = Message {
            id,
            chat,
            sender: self.me(),
            sender_name: None,
            from_me: true,
            timestamp: crate::util::now(),
            content,
            status: Delivery::Sent,
            delivered_at: None,
            read_at: None,
            quoted: self.quoted_of(raw.base_message()),
            reactions: Vec::new(),
            history_order: None,
            edited: false,
            mentions: Vec::new(),
            forwarded: false,
            thumbnail: None,
        };
        self.store_message(row, Some(raw.encode_to_vec()), None);
    }

    pub(super) fn pick_status_media(&self, request: u64) {
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(|| {
                let file = rfd::FileDialog::new()
                    .set_title("Choose a status photo or video")
                    .add_filter(
                        "Photos and MP4 video",
                        &["jpg", "jpeg", "png", "webp", "mp4"],
                    )
                    .pick_file();
                if let Some(path) = &file {
                    status_media_type(path)?;
                    if std::fs::metadata(path)
                        .map_err(|_| "Could not open the status file")?
                        .len()
                        > ATTACHMENT_DOWNLOAD_LIMIT
                    {
                        return Err("This status file is too large");
                    }
                }
                Ok(file)
            })
            .await
            .unwrap_or(Err("Could not choose a status file"));
            let _ = commands.send(Command::StatusMediaPicked { request, result });
        });
    }

    pub(super) fn post_status(&self, draft: crate::model::StatusDraft, reviewed: StatusPrivacy) {
        let Some(client) = self.client.clone().filter(|_| self.privacy_ready) else {
            self.emit(Event::StatusSent(Err(
                "Connect to WhatsApp to post a status",
            )));
            return;
        };
        let Some(audience) = client.status().audience() else {
            self.emit(Event::StatusSent(Err("Status audience is unavailable")));
            return;
        };
        if self.status_privacy(&audience) != reviewed {
            self.emit(Event::StatusSent(Err(
                "The status audience changed. Review it before posting",
            )));
            return;
        }
        let Some(recipients) = explicit_audience(&audience) else {
            self.emit(Event::StatusSent(Err(
                "A synced Only share with list is required",
            )));
            return;
        };
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let outcome = send_status(&client, draft, audience, &recipients).await;
            let result = match outcome {
                Ok((id, raw)) => {
                    let _ = commands.send(Command::StatusPosted {
                        session,
                        id,
                        raw: Box::new(raw),
                    });
                    Ok(())
                }
                Err(error) => Err(error),
            };
            let _ = commands.send(Command::StatusSent { session, result });
        });
    }

    pub(super) fn repost_status(&self, key: StatusKey) {
        let Some(row) = self
            .statuses
            .rows
            .get(&key)
            .filter(|row| row.post.can_repost && !expired(row.post.timestamp, crate::util::now()))
            .filter(|_| self.status_accessible(&key.sender))
        else {
            self.emit(Event::StatusSent(Err("This status cannot be reposted")));
            return;
        };
        let Some(client) = self.client.clone() else {
            self.emit(Event::StatusSent(Err(
                "Connect to WhatsApp to post a status",
            )));
            return;
        };
        let Some(audience) = client.status().audience() else {
            self.emit(Event::StatusSent(Err("Status audience is unavailable")));
            return;
        };
        let Some(recipients) = explicit_audience(&audience) else {
            self.emit(Event::StatusSent(Err(
                "A synced Only share with list is required",
            )));
            return;
        };
        let mut raw = row.raw.base_message().prepare_for_forward();
        if let Some(mut context) = context_of(&raw).cloned() {
            context.feature_eligibilities = MessageField::none();
            raw.set_context_info(context);
        }
        let commands = self.commands.clone();
        let session = self.star_session;
        tokio::spawn(async move {
            let result = if client.status().audience().as_deref() == Some(audience.as_ref()) {
                client
                    .status()
                    .send_raw(
                        raw.clone(),
                        &recipients,
                        StatusSendOptions::default().with_privacy(StatusPrivacySetting::AllowList),
                    )
                    .await
                    .map(|sent| {
                        let _ = commands.send(Command::StatusPosted {
                            session,
                            id: sent.stanza_id().to_string(),
                            raw: Box::new(raw),
                        });
                    })
                    .map_err(|_| "Could not repost this status")
            } else {
                Err("The status audience changed. Review it on your phone")
            };
            let _ = commands.send(Command::StatusSent { session, result });
        });
    }

    pub(super) fn status_posted(&mut self, id: String, raw: wa::Message) {
        if let Some(author) = self
            .me_lid
            .as_deref()
            .or(self.me_pn.as_deref())
            .and_then(Self::jid_of)
            && self.file_status(id, author, true, true, crate::util::now(), raw)
        {
            self.emit_statuses();
        }
    }
}

async fn send_status(
    client: &Client,
    draft: crate::model::StatusDraft,
    audience: Arc<Privacy>,
    recipients: &[Jid],
) -> Result<(String, wa::Message), &'static str> {
    let check_audience = || {
        if client.status().audience().as_deref() != Some(audience.as_ref()) {
            Err("The status audience changed. Review it on your phone")
        } else {
            Ok(())
        }
    };
    check_audience()?;
    let crate::model::StatusDraft {
        text,
        media,
        background,
        font,
    } = draft;
    let mut raw = if let Some(file) = &media {
        let mime = status_media_type(file)?;
        if tokio::fs::metadata(file)
            .await
            .map_err(|_| "Could not open the status file")?
            .len()
            > ATTACHMENT_DOWNLOAD_LIMIT
        {
            return Err("This status file is too large");
        }
        use tokio::io::AsyncReadExt as _;
        let mut bytes = Vec::new();
        tokio::fs::File::open(file)
            .await
            .map_err(|_| "Could not read the status file")?
            .take(ATTACHMENT_DOWNLOAD_LIMIT + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "Could not read the status file")?;
        if bytes.len() as u64 > ATTACHMENT_DOWNLOAD_LIMIT {
            return Err("This status file is too large");
        }
        prepare_media(client, bytes, mime, None, false, None)
            .await
            .map_err(|_| "Could not upload the status file")?
            .message
    } else {
        if text.trim().is_empty() {
            return Err("Enter text for your status");
        }
        let mut message = wa::Message::default();
        let mut body = wa::message::ExtendedTextMessage::default();
        body.background_argb = Some(background);
        body.text_argb = Some(0xffffffff);
        use crate::model::StatusFont;
        use wa::message::extended_text_message::FontType;
        body.font = Some(match font {
            StatusFont::Regular => FontType::SYSTEM,
            StatusFont::Bold => FontType::SYSTEM_BOLD,
            StatusFont::Monospace => FontType::COURIERPRIME_BOLD,
        });
        body.text = Some(text.clone());
        message.extended_text_message = MessageField::some(body);
        message
    };
    if media.is_some() && !text.trim().is_empty() {
        if let Some(image) = raw.image_message.as_option_mut() {
            image.caption = Some(text.clone());
        }
        if let Some(video) = raw.video_message.as_option_mut() {
            video.caption = Some(text);
        }
    }
    check_audience()?;
    let result = client
        .status()
        .send_raw(
            raw.clone(),
            recipients,
            StatusSendOptions::default().with_privacy(StatusPrivacySetting::AllowList),
        )
        .await
        .map_err(|_| "Could not post the status")?;
    Ok((result.stanza_id().to_string(), raw))
}

fn status_media_type(file: &Path) -> Result<&'static str, &'static str> {
    match mime_guess2::from_path(file).first_raw() {
        Some(mime @ ("image/jpeg" | "image/png" | "image/webp" | "video/mp4")) => Ok(mime),
        _ => Err("Choose a JPEG, PNG, WebP or MP4 file"),
    }
}

pub(super) fn clear_files(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_resolved_status_channel_wakes_the_viewer() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let key = StatusKey {
            sender: "15550000001@s.whatsapp.net".into(),
            id: "status".into(),
        };
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
            output.textures_delta.clear();
        }
        let woke = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = woke.clone();
        ctx.set_request_repaint_callback(move |_| {
            observed.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        worker.waker.attach(&ctx);
        let session = worker.star_session;
        worker
            .handle_command(Command::StatusChannelResolved {
                key: key.clone(),
                session,
                result: Ok("https://www.whatsapp.com/channel/test".into()),
            })
            .await;
        assert!(woke.load(std::sync::atomic::Ordering::Relaxed));
        assert!(
            matches!(events.try_recv(), Ok(Event::StatusChannelLink { key: found, result: Ok(_) }) if found == key)
        );
    }

    #[test]
    fn status_repost_requires_explicit_author_eligibility() {
        let mut message = wa::Message::default();
        let mut body = wa::message::ExtendedTextMessage::default();
        body.text = Some("A status that can be shared".into());
        message.extended_text_message = MessageField::some(body);
        let content = Content::text("A status that can be shared");
        assert!(!status_can_repost(&message, &content));
        let mut flags = wa::context_info::FeatureEligibilities::default();
        flags.can_be_reshared = Some(true);
        let mut context = wa::ContextInfo::default();
        context.feature_eligibilities = MessageField::some(flags);
        assert!(message.set_context_info(context));
        assert!(status_can_repost(&message, &content));
    }

    #[test]
    fn edited_status_privacy_keeps_story_preferences_and_rejects_empty_allowlist() {
        let mut previous = Privacy::default();
        previous.mode = Some(Mode::DENY_LIST.into());
        previous.modes = vec![Mode::DENY_LIST.into()];
        previous.user_jid = vec!["15550000001@s.whatsapp.net".into()];
        previous.share_to_ig = Some(true);
        let new = vec!["15550000002@s.whatsapp.net".to_owned()];

        let action =
            edited_privacy(&previous, StatusAudience::SelectedContacts, new.clone()).unwrap();
        assert_eq!(audience_mode(&action), StatusAudience::SelectedContacts);
        assert_eq!(action.user_jid, new);
        assert_eq!(action.share_to_ig, Some(true));
        assert_eq!(previous.user_jid.len(), 1);
        assert!(edited_privacy(&previous, StatusAudience::SelectedContacts, Vec::new()).is_none());

        previous.modes.push(Mode::CUSTOM_LIST.into());
        assert!(edited_privacy(&previous, StatusAudience::Contacts, Vec::new()).is_none());
    }

    #[test]
    fn viewed_photo_status_recovers_caption_and_thumbnail_from_the_archive() {
        let (mut worker, _, _, _) = super::super::receipt_tests::worker();
        let author: Jid = "15550000001@s.whatsapp.net".parse().unwrap();
        let mut image = wa::message::ImageMessage::default();
        image.caption = Some("In the garden".into());
        image.jpeg_thumbnail = Some(vec![0xff, 0xd8, 0xff]);
        let mut info = wa::context_info::ForwardedNewsletterMessageInfo::default();
        info.newsletter_jid = Some("123@newsletter".into());
        info.server_message_id = Some(7);
        let mut annotation = wa::InteractiveAnnotation::default();
        annotation.action = Some(wa::interactive_annotation::Action::Newsletter(Box::new(
            info,
        )));
        image.annotations.push(annotation);
        let mut raw = wa::Message::default();
        raw.image_message = MessageField::some(image);
        assert!(worker.file_status("photo".into(), author, false, true, crate::util::now(), raw));
        worker.statuses = Store::default();
        worker.restore_statuses();

        let post = &worker.statuses.rows.values().next().unwrap().post;
        assert!(post.seen);
        assert_eq!(
            post.channel,
            Some(StatusChannel {
                id: "123@newsletter".into(),
                server_id: Some(7),
            })
        );
        assert_eq!(post.thumbnail.as_deref(), Some(&[0xff, 0xd8, 0xff][..]));
        assert!(
            matches!(&post.content, Content::Image { caption: Some(text), .. } if text == "In the garden")
        );
    }

    #[test]
    fn photo_catalog_music_is_detected_from_its_annotation() {
        let picture = wa::message::ImageMessage::default();
        let mut message = wa::Message::default();
        message.image_message = MessageField::some(picture.clone());
        assert!(!image_has_catalog_music(&message));

        let mut music = wa::EmbeddedContent::default();
        music.content = Some(wa::embedded_content::Content::EmbeddedMusic(Box::default()));
        let mut annotation = wa::InteractiveAnnotation::default();
        annotation.embedded_content = MessageField::some(music);
        let mut picture = picture;
        picture.annotations.push(annotation);
        message.image_message = MessageField::some(picture);
        assert!(image_has_catalog_music(&message));
    }

    #[test]
    fn status_history_parses_only_status_and_keeps_its_color() {
        let mut envelope = wa::WebMessageInfo::default();
        let mut key = wa::MessageKey::default();
        key.id = Some("fixture".into());
        key.remote_jid = Some("status@broadcast".into());
        envelope.key = MessageField::some(key);
        envelope.message_timestamp = Some(100);
        let mut raw = wa::Message::default();
        let mut body = wa::message::ExtendedTextMessage::default();
        body.text = Some("Fixture".into());
        body.background_argb = Some(0xff123456);
        raw.extended_text_message = MessageField::some(body);
        envelope.message = MessageField::some(raw);
        let parsed = from_web(&envelope).unwrap();
        assert_eq!(viewable(&parsed.raw).unwrap().1, Some(0xff123456));
        assert!(expired(100, 100 + LIFETIME));
        envelope.key.as_option_mut().unwrap().remote_jid = Some("1@s.whatsapp.net".into());
        assert!(from_web(&envelope).is_none());
    }

    #[test]
    fn history_delivers_viewed_status_without_creating_a_chat() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let mut conversation = wa::Conversation::default();
        conversation.id = "status@broadcast".into();
        let now = u64::try_from(crate::util::now()).unwrap();
        for (id, already_viewed, receipt) in [
            (
                "viewed",
                Some(true),
                wa::web_message_info::Status::DELIVERY_ACK,
            ),
            ("unviewed", Some(false), wa::web_message_info::Status::READ),
            ("legacy", None, wa::web_message_info::Status::READ),
        ] {
            let mut key = wa::MessageKey::default();
            key.remote_jid = Some(conversation.id.clone());
            key.participant = Some("15550000123@s.whatsapp.net".into());
            key.id = Some(id.into());
            let mut message = wa::Message::default();
            message.conversation = Some("Fixture status".into());
            let mut envelope = wa::WebMessageInfo::default();
            envelope.key = MessageField::some(key);
            envelope.message = MessageField::some(message);
            envelope.message_timestamp = Some(now);
            envelope.status = Some(receipt);
            envelope.status_already_viewed = already_viewed;
            let mut entry = wa::HistorySyncMsg::default();
            entry.message = MessageField::some(envelope);
            conversation.messages.push(entry);
        }
        worker.apply_history(
            ParsedHistory {
                chats: vec![parse_conversation(conversation)],
                push_names: Vec::new(),
                lids: Vec::new(),
                stickers: Vec::new(),
            },
            true,
        );
        let posts = events
            .try_iter()
            .find_map(|event| match event {
                Event::Statuses(posts) => Some(posts),
                _ => None,
            })
            .unwrap();
        let seen: HashMap<_, _> = posts
            .iter()
            .map(|post| (post.key.id.as_str(), post.seen))
            .collect();
        assert_eq!(
            seen,
            HashMap::from([("viewed", true), ("unviewed", false), ("legacy", true)])
        );
        assert!(worker.archive.chat("status@broadcast").unwrap().is_none());
    }

    #[test]
    fn active_status_and_seen_state_survive_restart_while_expired_and_revoked_are_hidden() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let author: Jid = "15550000001@s.whatsapp.net".parse().unwrap();
        let now = crate::util::now();
        let mut text = wa::Message::default();
        text.conversation = Some("fixture".into());
        let key = StatusKey {
            sender: author.to_non_ad_string(),
            id: "active".into(),
        };

        assert!(worker.file_status(
            key.id.clone(),
            author.clone(),
            false,
            false,
            now,
            text.clone()
        ));
        worker.view_status(key.clone(), false);
        assert!(!worker.file_status(
            key.id.clone(),
            author.clone(),
            false,
            false,
            now,
            text.clone()
        ));

        assert!(worker.file_status(
            "removed".into(),
            author.clone(),
            false,
            false,
            now,
            text.clone()
        ));
        worker
            .archive
            .revoke_status(&author.to_non_ad_string(), "removed", now)
            .unwrap();
        worker
            .archive
            .save_status(&ArchivedStatus {
                author: author.to_non_ad_string(),
                id: "expired".into(),
                timestamp: now - LIFETIME,
                own: false,
                seen: false,
                raw: Some(text.encode_to_vec()),
            })
            .unwrap();

        worker.statuses = Store::default();
        worker.privacy_ready = false;
        events.try_iter().for_each(drop);
        worker.restore_statuses();
        assert_eq!(worker.statuses.rows.len(), 1);
        assert!(worker.statuses.rows[&key].post.seen);
        assert!(
            events
                .try_iter()
                .all(|event| !matches!(event, Event::Statuses(_)))
        );

        worker.reveal_private_content();
        assert!(events.try_iter().any(|event| matches!(event, Event::Statuses(posts) if posts.len() == 1 && posts[0].key == key)));
        assert!(!worker.file_status("removed".into(), author, false, false, now, text));
        assert_eq!(worker.archive.active_statuses(0).unwrap().len(), 2);
    }

    #[test]
    fn phone_status_views_only_mark_the_referenced_updates() {
        let (mut worker, events, _, _) = super::super::receipt_tests::worker();
        let author: Jid = "15550000001@s.whatsapp.net".parse().unwrap();
        let author_lid: Jid = "100000000000001@lid".parse().unwrap();
        worker.learn_lid(author_lid.user_base(), author.user_base());
        let other: Jid = "15550000002@s.whatsapp.net".parse().unwrap();
        let mut text = wa::Message::default();
        text.conversation = Some("fixture".into());
        let now = crate::util::now();
        let own: Jid = worker.me().parse().unwrap();
        let receipt = |recipient, ids: &[&str], actor, from_me| {
            wa_events::Receipt::builder()
                .source(MessageSource {
                    chat: Jid::status_broadcast(),
                    sender: actor,
                    recipient,
                    is_from_me: from_me,
                    ..Default::default()
                })
                .message_ids(ids.iter().map(|id| (*id).into()).collect())
                .timestamp(whatsapp_rust::wacore::time::now_utc())
                .r#type(ReceiptType::ReadSelf)
                .offline(true)
                .build()
        };
        for (sender, id) in [(&author, "viewed"), (&author, "new"), (&other, "viewed")] {
            assert!(worker.file_status(id.into(), sender.clone(), false, false, now, text.clone()));
        }
        let key = |sender: &Jid, id: &str| StatusKey {
            sender: sender.to_non_ad_string(),
            id: id.into(),
        };
        worker.on_receipt(&receipt(
            Some(author.clone()),
            &["viewed"],
            other.clone(),
            false,
        ));
        worker.on_receipt(&receipt(None, &["viewed"], own.clone(), true));
        assert!(!worker.statuses.rows[&key(&author, "viewed")].post.seen);
        worker.on_receipt(&receipt(
            Some(author_lid),
            &["viewed", "late"],
            own.clone(),
            true,
        ));
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::Statuses(posts)
            if posts.iter().any(|post| post.key == key(&author, "viewed") && post.seen)))
        );
        assert!(worker.file_status("late".into(), author.clone(), false, false, now, text));
        assert!(worker.statuses.rows[&key(&author, "late")].post.seen);
        assert!(!worker.statuses.rows[&key(&author, "new")].post.seen);
        assert!(!worker.statuses.rows[&key(&other, "viewed")].post.seen);

        worker.on_receipt(&receipt(None, &["new"], own, true));
        worker.statuses = Store::default();
        worker.restore_statuses();
        for id in ["viewed", "late", "new"] {
            assert!(worker.statuses.rows[&key(&author, id)].post.seen, "{id}");
        }
        assert!(!worker.statuses.rows[&key(&other, "viewed")].post.seen);
    }

    #[test]
    fn publication_requires_an_explicit_supported_audience() {
        use wa::sync_action_value::status_privacy_action::StatusDistributionMode;
        let mut audience = Privacy::default();
        assert!(explicit_audience(&audience).is_none());
        audience.mode = Some(StatusDistributionMode::ALLOW_LIST.into());
        audience.user_jid.push("123@s.whatsapp.net".into());
        assert_eq!(explicit_audience(&audience).unwrap().len(), 1);
        audience.user_jid.push("12@g.us".into());
        assert!(explicit_audience(&audience).is_none());
    }
}
