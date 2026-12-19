use super::*;

pub(super) fn save_attachment<E: std::fmt::Display>(
    locale: crate::i18n::Locale,
    name: &str,
    save: impl FnOnce(&Path) -> Result<(), E>,
) -> Option<Event> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(crate::i18n::gettext(locale, "Save attachment"))
        .set_file_name(name);
    if let Some(downloads) =
        directories::UserDirs::new().and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
    {
        dialog = dialog.set_directory(downloads);
    }
    let target = dialog.save_file()?;
    Some(match save(&target) {
        Ok(()) => Event::Info(
            crate::i18n::gettext(locale, "Saved {}").replacen(
                "{}",
                &target
                    .file_name()
                    .map_or_else(|| name.into(), |name| name.to_string_lossy()),
                1,
            ),
        ),
        Err(error) => Event::Error(
            crate::i18n::gettext(locale, "Could not save the attachment: {error}")
                .replace("{error}", &error.to_string()),
        ),
    })
}
use crate::model::{AttachmentMedia, DecodedImage};

impl Worker {
    pub(super) fn pick_attachments(
        &self,
        chat: ChatId,
        documents: bool,
        kind: Option<AttachmentMedia>,
    ) {
        let commands = self.commands.clone();
        tokio::task::spawn_blocking(move || {
            let picker = rfd::FileDialog::new().set_title("Send to WhatsApp");
            let filter: Option<(&str, &[&str])> = match kind {
                Some(AttachmentMedia::PhotoVideo) => Some((
                    "Photos and videos",
                    &["jpg", "jpeg", "png", "webp", "gif", "mp4", "3gp", "mov"],
                )),
                Some(AttachmentMedia::Audio) => {
                    Some(("Audio", &["mp3", "m4a", "aac", "amr", "ogg", "oga", "opus"]))
                }
                None => None,
            };
            let picker = match filter {
                Some((name, extensions)) => picker.add_filter(name, extensions),
                None => picker,
            };
            let mut paths = picker.pick_files().unwrap_or_default();
            if let Some((_, extensions)) = filter {
                paths.retain(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            extensions
                                .iter()
                                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
                        })
                });
            }
            let _ = commands.send(Command::Picked {
                chat,
                paths,
                documents,
            });
        });
    }

    pub(super) fn share_contact(&mut self, chat: ChatId, id: ChatId) {
        let id = self.canonical_str(&id);
        let contact = self.archive.contact(&id).ok().flatten();
        let phone = crate::model::phone_of(&id).and_then(crate::util::international_phone);
        let name = contact.as_ref().and_then(|contact| {
            contact
                .full_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
        });
        let Some((phone, name)) = phone.as_deref().zip(name) else {
            self.emit(Event::Error(
                crate::i18n::gettext(
                    self.locale,
                    "This saved contact no longer has a shareable number.",
                )
                .into_owned(),
            ));
            return;
        };
        if !matches!(self.archive.chat(&id), Ok(chat) if !chat.as_ref().is_some_and(|chat| chat.locked))
        {
            self.emit(Event::Error(
                crate::i18n::gettext(self.locale, "This contact cannot be shared.").into_owned(),
            ));
            return;
        }
        let Some(client) = self.connected_client() else {
            self.emit(Event::Error(
                crate::i18n::gettext(self.locale, "Not connected to WhatsApp").into_owned(),
            ));
            return;
        };
        let message = contact_message(name, phone);
        let Some(content) = classify(&message) else {
            return;
        };
        let id = client.generate_message_id().into_string();
        let row = attachment_row(chat.clone(), id, self.me(), content, Delivery::Pending);
        self.outbound(chat, row, message.encode_to_vec(), None);
    }

    pub(super) fn create_chat_event(
        &self,
        chat: ChatId,
        name: String,
        description: String,
        starts_at: i64,
    ) {
        let error = if name.trim().is_empty() || starts_at <= crate::util::now() {
            Some("Enter an event name and a future start time.")
        } else if !matches!(ChatKind::from_id(&chat), ChatKind::Direct | ChatKind::Group) {
            Some("Events cannot be sent to this chat.")
        } else if self.ephemeral_expiration(&chat).is_some() {
            Some("Events cannot be created in disappearing-message chats yet.")
        } else {
            None
        };
        let client = self.connected_client();
        let jid = Self::jid_of(&chat);
        let Some((client, jid)) = client.zip(jid).filter(|_| error.is_none()) else {
            self.emit(Event::ChatEventCreated {
                chat,
                error: Some(error.unwrap_or("Not connected to WhatsApp").into()),
            });
            return;
        };
        let description = description.trim();
        let params = whatsapp_rust::EventCreationParams::builder()
            .name(name.trim().to_owned())
            .maybe_description((!description.is_empty()).then(|| description.to_owned()))
            .start_time(starts_at)
            .build();
        let sender = self.me();
        let commands = self.commands.clone();
        let generation = self.account_session;
        tokio::spawn(async move {
            let result = async {
                let created = client
                    .events()
                    .create(jid, params)
                    .await
                    .map_err(|_| "Could not send the event. Please try again.".to_owned())?;
                let sent = created.send_result();
                let content = classify(&sent.message).ok_or_else(|| {
                    "The event was sent but its local message could not be opened.".to_owned()
                })?;
                let row = attachment_row(
                    chat.clone(),
                    sent.message_id.to_string(),
                    sender,
                    content,
                    Delivery::Sent,
                );
                Ok((Box::new(row), sent.message.encode_to_vec()))
            }
            .await;
            let _ = commands.send(Command::ChatEventSent {
                chat,
                generation,
                result,
            });
        });
    }

    pub(super) fn capture_photo(&self, chat: ChatId) {
        let commands = self.commands.clone();
        let generation = self.account_session;
        tokio::task::spawn_blocking(move || {
            let result = take_photo();
            let _ = commands.send(Command::PhotoCaptured {
                chat,
                generation,
                result,
            });
        });
    }
}

fn contact_message(name: &str, phone: &str) -> wa::Message {
    let escaped = name
        .replace('\\', "\\\\")
        .replace("\r\n", "\\n")
        .replace(['\r', '\n'], "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,");
    let mut card = wa::message::ContactMessage::default();
    card.display_name = Some(name.to_owned());
    card.vcard = Some(format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:{escaped}\r\nTEL;TYPE=CELL;waid={phone}:+{phone}\r\nEND:VCARD\r\n"
    ));
    let mut message = wa::Message::default();
    message.contact_message = MessageField::some(card);
    message
}

pub(super) fn event_content(event: &wa::message::EventMessage) -> Content {
    Content::Event {
        name: event.name.clone().unwrap_or_default(),
        description: non_empty(&event.description),
        starts_at: event.start_time.filter(|time| *time > 0),
        ends_at: event.end_time.filter(|time| *time > 0),
        canceled: event.is_canceled.unwrap_or(false),
    }
}

fn attachment_row(
    chat: ChatId,
    id: String,
    sender: ChatId,
    content: Content,
    status: Delivery,
) -> Message {
    Message {
        id,
        chat,
        sender,
        sender_name: None,
        from_me: true,
        timestamp: crate::util::now(),
        content,
        status,
        delivered_at: None,
        read_at: None,
        quoted: None,
        reactions: Vec::new(),
        history_order: None,
        edited: false,
        mentions: Vec::new(),
        forwarded: false,
        thumbnail: None,
    }
}

fn take_photo() -> Result<DecodedImage, String> {
    let mut source = crate::camera::Source::open(None, (1280, 720), 24)?;
    let size @ (width, height) = source.size();
    let mut yuv = vec![0; width * height * 3 / 2];
    let mut frames = 0;
    for _ in 0..12 {
        match source.read(&mut yuv, size) {
            crate::camera::Read::Frame(_) => frames += 1,
            crate::camera::Read::Idle => {}
            crate::camera::Read::Ended => break,
        }
        if frames >= 4 {
            break;
        }
    }
    source.stop();
    if frames == 0 {
        return Err("The camera did not provide a photo.".into());
    }
    Ok(DecodedImage {
        width,
        height,
        bytes: photo_rgba(&yuv, width, height),
    })
}

fn photo_rgba(yuv: &[u8], width: usize, height: usize) -> Vec<u8> {
    let (luma, chroma) = yuv.split_at(width * height);
    let (blue, red) = chroma.split_at(width * height / 4);
    let mut rgba = Vec::with_capacity(width * height * 4);
    let channel = |value: i32| ((value + 128) >> 8).clamp(0, 255) as u8;
    for (index, pixel) in luma.iter().enumerate() {
        let x = index % width;
        let y = index / width;
        let chroma_index = (y / 2) * (width / 2) + x / 2;
        let luma = (i32::from(*pixel) - 16).max(0) * 298;
        let u = i32::from(blue[chroma_index]) - 128;
        let v = i32::from(red[chroma_index]) - 128;
        rgba.extend([
            channel(luma + 409 * v),
            channel(luma - 100 * u - 208 * v),
            channel(luma + 516 * u),
            255,
        ]);
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_a_contact_sends_a_vcard_without_injected_properties() {
        let message = contact_message("Ada, Example\nTEL:+11111111111", "15550001111");
        let Some(Content::Contact {
            display_name,
            vcard,
        }) = classify(&message)
        else {
            panic!("contact did not classify");
        };
        assert_eq!(display_name, "Ada, Example\nTEL:+11111111111");
        assert!(vcard.contains(r"FN:Ada\, Example\nTEL:+11111111111"));
        assert_eq!(
            vcard
                .lines()
                .filter(|line| line.starts_with("TEL"))
                .collect::<Vec<_>>(),
            ["TEL;TYPE=CELL;waid=15550001111:+15550001111"]
        );
    }

    #[test]
    fn incoming_event_keeps_its_time_and_cancel_state() {
        let mut event = wa::message::EventMessage::default();
        event.name = Some("Planning meeting".into());
        event.start_time = Some(1_800_000_000);
        event.end_time = Some(1_800_003_600);
        event.is_canceled = Some(true);
        let mut message = wa::Message::default();
        message.event_message = MessageField::some(event);
        assert!(matches!(classify(&message), Some(Content::Event {
            name, starts_at: Some(1_800_000_000), ends_at: Some(1_800_003_600), canceled: true, ..
        }) if name == "Planning meeting"));
    }

    #[test]
    fn camera_photo_preserves_rgba_pixel_order() {
        let pixels = photo_rgba(&[16, 235, 235, 16, 128, 128], 2, 2);
        assert_eq!(
            &pixels,
            &[
                0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255
            ]
        );
    }
}
