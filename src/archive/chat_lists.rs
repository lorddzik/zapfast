use rusqlite::params;

use super::{Archive, Result};
use crate::model::{ChatFilter, WhatsAppList, WhatsAppListRule};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS whatsapp_lists (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    position INTEGER NOT NULL,
    active INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS whatsapp_list_members (
    list TEXT NOT NULL,
    chat TEXT NOT NULL,
    member INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (chat, list)
);";

impl Archive {
    pub fn whatsapp_lists(&self) -> Result<Vec<WhatsAppList>> {
        let mut query = self.connection.prepare(
            "SELECT id, name, kind FROM whatsapp_lists WHERE active = 1 ORDER BY position, id",
        )?;
        query
            .query_map([], |row| {
                let kind: String = row.get(2)?;
                let rule = match kind.as_str() {
                    "unread" => WhatsAppListRule::Filter(ChatFilter::Unread),
                    "groups" => WhatsAppListRule::Filter(ChatFilter::Groups),
                    "favorites" => WhatsAppListRule::Filter(ChatFilter::Favorites),
                    "private" => WhatsAppListRule::Filter(ChatFilter::Private),
                    "channels" => WhatsAppListRule::Filter(ChatFilter::Channels),
                    "communities" => WhatsAppListRule::Communities,
                    _ => WhatsAppListRule::Members,
                };
                Ok(WhatsAppList {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    rule,
                })
            })?
            .collect()
    }

    pub fn save_whatsapp_list(
        &self,
        id: &str,
        name: Option<&str>,
        kind: Option<&str>,
        position: Option<i32>,
        active: Option<bool>,
        updated_at: i64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO whatsapp_lists VALUES (?1, COALESCE(?2, ''), COALESCE(?3, 'members'),
                 COALESCE(?4, 2147483647), COALESCE(?5, 1), ?6)
             ON CONFLICT(id) DO UPDATE SET name = COALESCE(?2, name), kind = COALESCE(?3, kind),
                 position = COALESCE(?4, position), active = COALESCE(?5, active), updated_at = ?6
             WHERE ?6 >= updated_at",
            params![id, name, kind, position, active, updated_at],
        )?;
        Ok(())
    }

    pub fn save_whatsapp_list_membership(
        &self,
        list: &str,
        chat: &str,
        member: bool,
        updated_at: i64,
    ) -> Result<()> {
        self.connection.execute(
            "INSERT INTO whatsapp_list_members VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chat, list) DO UPDATE SET member = ?3, updated_at = ?4
             WHERE ?4 >= updated_at",
            params![list, chat, member, updated_at],
        )?;
        Ok(())
    }

    pub fn whatsapp_lists_of(&self, chat: &str) -> Result<Vec<String>> {
        let mut query = self.connection.prepare(
            "SELECT list FROM whatsapp_list_members JOIN whatsapp_lists ON id = list
             WHERE chat = ?1 AND member = 1 AND active = 1",
        )?;
        query.query_map(params![chat], |row| row.get(0))?.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_updates_whatsapp_lists_keep_order_and_latest_membership() {
        let archive = Archive::in_memory().unwrap();
        let chat = "15550000000@s.whatsapp.net";
        let lists = ["wa-list:2", "wa-list:1"];
        archive
            .save_whatsapp_list_membership(lists[0], chat, true, 20)
            .unwrap();
        archive
            .save_whatsapp_list(
                lists[0],
                Some("Study"),
                Some("members"),
                Some(1),
                Some(true),
                20,
            )
            .unwrap();
        archive
            .save_whatsapp_list(
                lists[1],
                Some("Groups"),
                Some("groups"),
                Some(2),
                Some(true),
                20,
            )
            .unwrap();
        archive
            .save_whatsapp_list(lists[0], Some("Old"), None, Some(8), None, 10)
            .unwrap();
        let shown = archive.whatsapp_lists().unwrap();
        assert_eq!(
            shown
                .iter()
                .map(|list| list.id.as_str())
                .collect::<Vec<_>>(),
            lists
        );
        assert_eq!(shown[0].name, "Study");
        assert_eq!(archive.whatsapp_lists_of(chat).unwrap(), [lists[0]]);
        archive
            .save_whatsapp_list_membership(lists[0], chat, false, 30)
            .unwrap();
        archive
            .save_whatsapp_list_membership(lists[0], chat, true, 25)
            .unwrap();
        assert!(archive.whatsapp_lists_of(chat).unwrap().is_empty());
        archive
            .save_whatsapp_list(lists[0], None, None, None, Some(false), 40)
            .unwrap();
        assert_eq!(archive.whatsapp_lists().unwrap().len(), 1);
    }
}
