//! Where the reader was in each chat: coming back shows the same message in
//! the same spot, with the older pages already loaded.

use std::collections::VecDeque;

use oxigram_core::store::chats::MessageRow;

/// Chats remembered at once; each keeps its loaded rows.
const KEPT: usize = 8;

#[derive(Clone)]
pub struct Place {
    pub peer: i64,
    pub rows: Vec<MessageRow>,
    pub history_done: bool,
    /// The message at the top of the view, and how much of it is above.
    pub top: i32,
    pub offset: f32,
}

#[derive(Default)]
pub struct Places(VecDeque<Place>);

impl Places {
    pub fn put(&mut self, place: Place) {
        self.forget(place.peer);
        self.0.push_back(place);
        while self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    /// Takes the chat's place out: it is stored anew when the chat is left.
    pub fn take(&mut self, peer: i64) -> Option<Place> {
        let at = self.0.iter().position(|p| p.peer == peer)?;
        self.0.remove(at)
    }

    pub fn forget(&mut self, peer: i64) {
        self.0.retain(|p| p.peer != peer);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Brings remembered rows up to date with the newest page (both oldest
/// first). False when the two do not meet: messages in between are unknown.
pub fn merge(rows: &mut Vec<MessageRow>, fresh: Vec<MessageRow>) -> bool {
    let (Some(first), Some(last)) = (fresh.first().map(|m| m.id), rows.last().map(|m| m.id)) else {
        return false;
    };
    if first > last {
        return false;
    }
    // Within the fresh page it is the truth: edits, deletions, new ones.
    rows.retain(|m| m.id < first);
    rows.extend(fresh);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(ids: &[i32]) -> Vec<MessageRow> {
        ids.iter()
            .map(|&id| MessageRow {
                id,
                peer_id: 1,
                sender_id: None,
                sender_name: String::new(),
                sender_photo: None,
                date: 0,
                text: String::new(),
                kind: "text".into(),
                outgoing: false,
                edited: false,
                image_w: 0,
                image_h: 0,
                file_name: String::new(),
                file_size: 0,
                playable: false,
                duration: 0,
                waveform: Vec::new(),
                track: String::new(),
                buttons: Vec::new(),
                comments: 0,
                grouped_id: None,
                reactions: Vec::new(),
                reply_to_id: None,
                entities: Vec::new(),
                web: None,
            })
            .collect()
    }

    fn ids(rows: &[MessageRow]) -> Vec<i32> {
        rows.iter().map(|m| m.id).collect()
    }

    #[test]
    fn older_pages_stay_and_the_newest_is_refreshed() {
        let mut kept = rows(&[1, 2, 3, 4]);
        // 4 was deleted meanwhile, 5 arrived.
        assert!(merge(&mut kept, rows(&[3, 5])));
        assert_eq!(ids(&kept), vec![1, 2, 3, 5]);
        assert!(!merge(&mut kept, rows(&[9, 10])), "a gap");
    }
}
