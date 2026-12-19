use std::collections::BTreeMap;

use rusqlite::params;

use super::{Archive, Result};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS group_member_tags (
    chat TEXT NOT NULL,
    member TEXT NOT NULL,
    tag TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (chat, member)
);";

impl Archive {
    pub fn save_member_tag(
        &self,
        chat: &str,
        member: &str,
        tag: &str,
        timestamp: i64,
    ) -> Result<bool> {
        let changed = self.connection.execute(
            "INSERT INTO group_member_tags VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chat, member) DO UPDATE SET tag = ?3, updated_at = ?4
             WHERE ?4 > updated_at OR (?4 = updated_at AND ?3 = '' AND tag <> '')",
            params![chat, member, tag, timestamp],
        )?;
        Ok(changed != 0)
    }

    pub fn member_tags(&self, chat: &str) -> Result<BTreeMap<String, String>> {
        let mut query = self
            .connection
            .prepare("SELECT member, tag FROM group_member_tags WHERE chat = ?1 AND tag <> ''")?;
        query
            .query_map(params![chat], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_updates_member_tags_are_group_scoped_and_clear_persists() {
        let archive = Archive::in_memory().unwrap();
        let person = "15550000000@s.whatsapp.net";
        assert!(
            archive
                .save_member_tag("1@g.us", person, "Organizer", 50)
                .unwrap()
        );
        assert!(
            archive
                .save_member_tag("2@g.us", person, "Player", 50)
                .unwrap()
        );
        assert!(archive.save_member_tag("1@g.us", person, "", 60).unwrap());
        assert!(
            !archive
                .save_member_tag("1@g.us", person, "Organizer", 50)
                .unwrap()
        );
        assert!(archive.member_tags("1@g.us").unwrap().is_empty());
        assert_eq!(archive.member_tags("2@g.us").unwrap()[person], "Player");
    }
}
