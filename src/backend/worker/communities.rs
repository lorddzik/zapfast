use super::*;
use crate::model::{Community, CommunityGroup, CommunityGroupKind, SpaceKind};
use whatsapp_rust::{GroupHierarchy, GroupOverview, SubgroupKind};

fn topology(groups: impl IntoIterator<Item = GroupOverview>) -> Vec<Community> {
    let mut parents = std::collections::BTreeMap::new();
    for group in groups {
        let id = group.id.to_non_ad_string();
        let name = group.subject.unwrap_or_default();
        match group.hierarchy {
            GroupHierarchy::Community => {
                let parent: &mut Community =
                    parents.entry(id.clone()).or_insert_with(|| Community {
                        id,
                        name: String::new(),
                        groups: Vec::new(),
                    });
                if !name.trim().is_empty() {
                    parent.name = name;
                }
            }
            GroupHierarchy::Subgroup { parent, kind } => {
                let parent = parent.to_non_ad_string();
                let entry = parents.entry(parent.clone()).or_insert_with(|| Community {
                    id: parent,
                    name: String::new(),
                    groups: Vec::new(),
                });
                let kind = match kind {
                    SubgroupKind::Announcement => CommunityGroupKind::Announcement,
                    SubgroupKind::General => CommunityGroupKind::General,
                    _ => CommunityGroupKind::Group,
                };
                if !entry.groups.iter().any(|group| group.id == id) {
                    entry.groups.push(CommunityGroup { id, name, kind });
                }
            }
            _ => {}
        }
    }
    let mut communities: Vec<_> = parents.into_values().collect();
    for community in &mut communities {
        community
            .groups
            .sort_by(|a, b| (a.kind, &a.name, &a.id).cmp(&(b.kind, &b.name, &b.id)));
    }
    communities.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    communities
}

impl Worker {
    pub(super) fn create_space(&self, kind: SpaceKind, name: String, description: String) {
        let Some(client) = self.connected_client().filter(|_| self.privacy_ready) else {
            self.emit(Event::SpaceCreated {
                kind,
                result: Err("Connect to WhatsApp to continue"),
            });
            return;
        };
        let commands = self.commands.clone();
        let session = self.account_session;
        tokio::spawn(async move {
            let description = (!description.is_empty()).then_some(description.as_str());
            let result = match kind {
                SpaceKind::Channel => client
                    .newsletter()
                    .create(&name, description)
                    .await
                    .map(|channel| (channel.jid.to_non_ad_string(), channel.name, false))
                    .map_err(|_| "Could not create the channel"),
                SpaceKind::Community => create_community(&client, name, description).await,
            };
            let _ = commands.send(Command::SpaceCreated {
                session,
                kind,
                result,
            });
        });
    }

    pub(super) fn space_created(
        &mut self,
        kind: SpaceKind,
        result: Result<(ChatId, String, bool), &'static str>,
    ) {
        let result = result.map(|(id, name, description_failed)| {
            if description_failed {
                self.emit(Event::Info(
                    crate::i18n::gettext(
                        self.locale,
                        "Community created. Set its description from your phone",
                    )
                    .into_owned(),
                ));
            }
            match kind {
                SpaceKind::Channel => {
                    if self.archive.ensure_chat(&id, &name).is_err() {
                        self.emit(Event::Info(
                            crate::i18n::gettext(
                                self.locale,
                                "Channel created on WhatsApp. Could not save it here",
                            )
                            .into_owned(),
                        ));
                        return id;
                    }
                    // A subscribed-list response started before the create would drop this row.
                    self.channel_list_generation = self.channel_list_generation.wrapping_add(1);
                    self.emit_chat(&id);
                }
                SpaceKind::Community => {
                    let mut communities = self.archive.local_communities();
                    if !communities.iter().any(|community| community.id == id) {
                        communities.push(Community {
                            id: id.clone(),
                            name,
                            groups: Vec::new(),
                        });
                        communities.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
                        if self.archive.set_communities(&communities).is_err() {
                            self.emit(Event::Info(
                                crate::i18n::gettext(
                                    self.locale,
                                    "Community created on WhatsApp. Could not save it here",
                                )
                                .into_owned(),
                            ));
                            return id;
                        }
                    }
                    self.community_query = None;
                    self.community_refresh_again = false;
                    self.refresh_local_communities();
                    self.refresh_communities();
                }
            }
            id
        });
        self.emit(Event::SpaceCreated { kind, result });
    }

    pub(super) fn emit_local_communities(&self) {
        self.emit(Event::LocalCommunities(self.archive.local_communities()));
    }

    pub(super) fn refresh_local_communities(&mut self) {
        self.emit_local_communities();
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.community_query.is_some() {
            self.community_refresh_again = true;
            return;
        }
        self.community_generation = self.community_generation.wrapping_add(1);
        let generation = self.community_generation;
        self.community_query = Some(generation);
        let commands = self.commands.clone();
        tokio::spawn(async move {
            let groups = client.groups();
            let community = client.community();
            let result = tokio::join!(groups.list_participating(), community.list_participating());
            let snapshot = match result {
                (Ok(joined), Ok(parents)) => Some(topology(joined.into_iter().chain(parents))),
                _ => None,
            };
            let _ = commands.send(Command::CommunitiesListed {
                generation,
                snapshot,
            });
        });
    }

    pub(super) fn communities_listed(&mut self, generation: u64, snapshot: Option<Vec<Community>>) {
        if self.community_query != Some(generation) {
            return;
        }
        self.community_query = None;
        if let Some(snapshot) = snapshot {
            for community in &snapshot {
                for group in &community.groups {
                    if matches!(self.archive.chat(&group.id), Ok(None))
                        && matches!(self.archive.removal_point(&group.id), Ok(None))
                        && self.archive.ensure_chat(&group.id, &group.name).is_ok()
                    {
                        let _ = self.archive.set_group_info(&group.id, None, &[], true);
                        self.request_group_info(&group.id, true);
                    }
                }
            }
            if self.archive.set_communities(&snapshot).is_ok() {
                self.emit_local_communities();
                self.emit_chats();
            }
        }
        if std::mem::take(&mut self.community_refresh_again) {
            self.refresh_local_communities();
        }
    }
}

async fn create_community(
    client: &Client,
    name: String,
    description: Option<&str>,
) -> Result<(ChatId, String, bool), &'static str> {
    use whatsapp_rust::{CommunityError, CreateCommunityOptions, GroupDescription};

    let mut options =
        CreateCommunityOptions::new(name.clone()).map_err(|_| "Use a valid community name")?;
    if let Some(description) = description {
        options = options.with_description(
            GroupDescription::new(description)
                .map_err(|_| "Use a shorter community description")?,
        );
    }
    match client.community().create(options).await {
        Ok(created) => Ok((created.metadata.id.to_non_ad_string(), name, false)),
        Err(CommunityError::ConfigurationFailed { created_jid, .. }) => {
            Ok((created_jid.to_non_ad_string(), name, true))
        }
        Err(_) => Err("Could not create the community"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use whatsapp_rust::GroupMetadata;

    #[test]
    fn groups_follow_the_library_hierarchy_and_announcements_sort_first() {
        let parent_id: Jid = "100@g.us".parse().unwrap();
        let mut parent = GroupMetadata::new(parent_id.clone());
        parent.is_parent_group = true;
        parent.subject = Some("Neighborhood".into());

        let mut regular = GroupMetadata::new("200@g.us".parse().unwrap());
        regular.parent_group_jid = Some(parent_id.clone());
        regular.subject = Some("Events".into());

        let mut announcement = GroupMetadata::new("300@g.us".parse().unwrap());
        announcement.parent_group_jid = Some(parent_id);
        announcement.is_default_sub_group = true;
        let standalone = GroupMetadata::new("400@g.us".parse().unwrap());

        let snapshot = topology(
            [&regular, &standalone, &announcement, &parent, &regular]
                .into_iter()
                .map(GroupOverview::from),
        );
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot[0].name, "Neighborhood");
        assert_eq!(snapshot[0].groups.len(), 2);
        assert_eq!(snapshot[0].groups[0].kind, CommunityGroupKind::Announcement);
        assert_eq!(snapshot[0].groups[1].id, "200@g.us");
    }
}
