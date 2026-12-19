use super::*;
use crate::model::{ChannelReaction, Community};

pub(crate) struct ArchivedStatus {
    pub author: String,
    pub id: String,
    pub timestamp: i64,
    pub own: bool,
    pub seen: bool,
    pub raw: Option<Vec<u8>>,
}

impl Archive {
    pub(crate) fn save_status(&self, status: &ArchivedStatus) -> Result<()> {
        self.connection.execute(
            "INSERT INTO status_updates(author, id, timestamp, own, seen, raw)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(author, id) DO UPDATE SET seen = seen OR excluded.seen",
            params![
                status.author,
                status.id,
                status.timestamp,
                status.own,
                status.seen,
                status.raw
            ],
        )?;
        Ok(())
    }

    pub(crate) fn mark_status_seen(&self, author: &str, id: &str) -> Result<()> {
        self.connection.execute(
            "UPDATE status_updates SET seen = 1 WHERE author = ?1 AND id = ?2",
            params![author, id],
        )?;
        Ok(())
    }

    pub(crate) fn revoke_status(&self, author: &str, id: &str, at: i64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO status_updates(author, id, timestamp, own, seen, raw)
             VALUES (?1, ?2, ?3, 0, 0, NULL)
             ON CONFLICT(author, id) DO UPDATE SET raw = NULL, timestamp = excluded.timestamp",
            params![author, id, at],
        )?;
        Ok(())
    }

    pub(crate) fn purge_statuses(&self, cutoff: i64) -> Result<()> {
        self.connection
            .execute("DELETE FROM status_updates WHERE timestamp <= ?1", [cutoff])?;
        Ok(())
    }

    pub(crate) fn active_statuses(&self, cutoff: i64) -> Result<Vec<ArchivedStatus>> {
        let mut query = self.connection.prepare(
            "SELECT author, id, timestamp, own, seen, raw
             FROM status_updates WHERE timestamp > ?1",
        )?;
        query
            .query_map([cutoff], |row| {
                Ok(ArchivedStatus {
                    author: row.get(0)?,
                    id: row.get(1)?,
                    timestamp: row.get(2)?,
                    own: row.get(3)?,
                    seen: row.get(4)?,
                    raw: row.get(5)?,
                })
            })?
            .collect()
    }

    pub fn local_communities(&self) -> Vec<Community> {
        self.meta("community_memberships")
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn set_communities(&self, communities: &[Community]) -> Result<()> {
        let json = serde_json::to_string(communities)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        self.set_meta("community_memberships", &json)
    }

    pub fn index_channel_post(&self, chat: &str, id: &str, server_id: u64) -> Result<()> {
        self.connection.execute(
            "INSERT INTO channel_posts(chat, id, server_id) VALUES (?1, ?2, ?3)
             ON CONFLICT(chat, server_id) DO UPDATE SET id = excluded.id",
            params![chat, id, server_id.to_string()],
        )?;
        Ok(())
    }

    pub fn channel_post(&self, chat: &str, server_id: u64) -> Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT id FROM channel_posts WHERE chat = ?1 AND server_id = ?2",
                params![chat, server_id.to_string()],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn channel_server_id(&self, chat: &str, id: &str) -> Result<Option<u64>> {
        let raw: Option<String> = self
            .connection
            .query_row(
                "SELECT server_id FROM channel_posts WHERE chat = ?1 AND id = ?2",
                params![chat, id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|value| value.parse().ok()))
    }

    pub fn set_channel_reactions(
        &self,
        chat: &str,
        id: &str,
        reactions: &[ChannelReaction],
    ) -> Result<()> {
        let json = serde_json::to_string(reactions)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        self.connection.execute(
            "UPDATE channel_posts SET reactions = ?3 WHERE chat = ?1 AND id = ?2",
            params![chat, id, json],
        )?;
        Ok(())
    }

    pub fn channel_reactions(&self, chat: &str) -> Result<Vec<(String, Vec<ChannelReaction>)>> {
        let mut statement = self.connection.prepare(
            "SELECT id, reactions FROM channel_posts WHERE chat = ?1 AND reactions <> '[]'",
        )?;
        statement
            .query_map([chat], |row| {
                let json: String = row.get(1)?;
                Ok((row.get(0)?, serde_json::from_str(&json).unwrap_or_default()))
            })?
            .collect()
    }
}
