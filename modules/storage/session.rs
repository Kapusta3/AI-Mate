use super::*;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Row {
    chat: Chat,
    touched: i64,
    approval: ApprovalMode,
}

#[derive(Default)]
pub(super) struct Session {
    next: i64,
    chats: BTreeMap<i64, Row>,
    pub general: Option<String>,
    pub disabled: bool,
    pub smile: bool,
    pub desktop: Option<String>,
    pub companion: Option<(String, String)>,
    pub close: CloseMode,
    pub preferences: (i16, bool, bool),
}

impl Session {
    fn insert(&mut self, draft: &str) -> i64 {
        self.next += 1;
        let id = self.next;
        self.chats.insert(
            id,
            Row {
                chat: Chat {
                    id,
                    draft: draft.into(),
                    ..Default::default()
                },
                touched: now(),
                ..Default::default()
            },
        );
        id
    }

    fn row(&mut self, id: i64) -> Result<&mut Row> {
        self.chats
            .get_mut(&id)
            .ok_or_else(|| "Чат не найден".into())
    }

    pub fn approval_mode(&self, id: i64) -> ApprovalMode {
        self.chats
            .get(&id)
            .map(|row| row.approval)
            .unwrap_or_default()
    }

    pub fn set_approval_mode(&mut self, id: i64, mode: ApprovalMode, draft: &str) -> Result<i64> {
        let id = if id == 0 { self.insert(draft) } else { id };
        self.row(id)?.approval = mode;
        Ok(id)
    }

    pub fn list(&self) -> Vec<Summary> {
        let mut rows: Vec<_> = self
            .chats
            .values()
            .map(|row| {
                let chat = &row.chat;
                (chat.id, chat.name(), row.touched, 2 * chat.turns.len())
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse((r.2, r.0)));
        rows
    }

    pub fn load(&self, id: i64) -> Result<Chat> {
        self.chats
            .get(&id)
            .map(|row| row.chat.clone())
            .ok_or_else(|| "Чат не найден".into())
    }

    pub fn save(&mut self, chat: &mut Chat) -> Result<()> {
        if chat.id == 0 {
            if chat.turns.is_empty() && chat.draft.is_empty() && chat.title.is_empty() {
                return Ok(());
            }
            chat.id = self.insert("");
        }
        let row = self.row(chat.id)?;
        if serde_json::to_vec(&row.chat.turns).map_err(err)?
            != serde_json::to_vec(&chat.turns).map_err(err)?
        {
            row.touched = now();
        }
        row.chat = chat.clone();
        if !chat.turns.is_empty() {
            row.chat.title = chat.name();
        }
        Ok(())
    }

    pub fn rename(&mut self, id: i64, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err("Введите название".into());
        }
        self.row(id)?.chat.title = title.into();
        Ok(())
    }

    pub fn delete(&mut self, id: i64) {
        self.chats.remove(&id);
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
