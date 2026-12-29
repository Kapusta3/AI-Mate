use crate::provider::Profile;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize, Clone)]
pub struct Turn {
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub generated: Vec<String>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub actions: Vec<crate::activity::Activity>,
    #[serde(flatten)]
    pub usage: crate::provider::TokenUsage,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub previews:Vec<(String,String)>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub display:Option<String>,
    pub question: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_ms: Option<u64>,
    // Preserve explanations from older versions when a chat is saved again.
    #[serde(default, rename = "explanation", skip_serializing_if = "String::is_empty")]
    pub legacy_explanation: String,
    pub profile: Option<Profile>,
    pub elapsed_ms: u64,
}
#[derive(Default, Clone)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub turns: Vec<Turn>,
    pub draft: String,
}
impl Chat {
    pub fn context(&self, p: &Profile, limit: Option<usize>) -> Vec<(String, String)> {
        let mut history: Vec<_> = self.turns[..limit.unwrap_or(self.turns.len())]
            .iter()
            .rev()
            .take_while(|t| {
                t.profile
                    .as_ref()
                    .is_some_and(|v| v.name == p.name && v.url == p.url && v.codex == p.codex)
            })
            .take(12)
            .map(|t| (t.question.clone(), crate::provider::split_thought(&t.answer).1.to_owned()))
            .collect();
        history.reverse();
        history
    }
    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.turns
            .first()
            .map(|t| {
                t.question
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(42)
                    .collect()
            })
            .unwrap_or("Новый диалог".into())
    }
}
pub struct Store(Connection);
impl Store {
    pub fn open() -> Result<Self, String> {
        let dir = crate::connections::path()
            .and_then(|p| p.parent().map(|p| p.to_owned()))
            .ok_or("Нет папки данных")?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Self::init(Connection::open(dir.join("history.sqlite3")).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    }
    fn init(db: Connection) -> rusqlite::Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS avatar_settings(id INTEGER PRIMARY KEY, smile BOOLEAN NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS window_settings(id INTEGER PRIMARY KEY, close_mode TEXT NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY, scale INTEGER NOT NULL, collapsed BOOLEAN NOT NULL, reactions BOOLEAN NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS chats(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, turns TEXT NOT NULL, draft TEXT NOT NULL, touched INTEGER NOT NULL);")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS companion(id INTEGER PRIMARY KEY,name TEXT NOT NULL,instruction TEXT NOT NULL)")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS desktop(id INTEGER PRIMARY KEY,data TEXT NOT NULL)",
        )?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS general_settings(id INTEGER PRIMARY KEY,data TEXT NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS companion_visibility(id INTEGER PRIMARY KEY, hidden BOOLEAN NOT NULL)")?;
        Ok(Self(db))
    }
    pub fn general(&self) -> Option<String> {
        self.0
            .query_row("SELECT data FROM general_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .ok()
    }
    pub fn save_general(&self, s: String) -> rusqlite::Result<usize> {
        self.0
            .execute("INSERT OR REPLACE INTO general_settings VALUES(1,?)", [s])
    }
    pub fn disabled_by_client(&self) -> bool {
        self.0
            .query_row(
                "SELECT hidden FROM companion_visibility WHERE id=1",
                [],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }
    pub fn set_disabled(&self, hidden: bool) -> rusqlite::Result<usize> {
        self.0.execute(
            "INSERT OR REPLACE INTO companion_visibility VALUES(1,?)",
            [hidden],
        )
    }
    pub fn smile(&self) -> rusqlite::Result<bool> {
        use rusqlite::OptionalExtension;
        Ok(self
            .0
            .query_row("SELECT smile FROM avatar_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?
            .unwrap_or(false))
    }
    pub fn set_smile(&self, enabled: bool) -> rusqlite::Result<usize> {
        self.0.execute(
            "INSERT OR REPLACE INTO avatar_settings VALUES (1, ?)",
            [enabled],
        )
    }
    pub fn desktop(&self) -> rusqlite::Result<Option<String>> {
        use rusqlite::OptionalExtension;
        self.0
            .query_row("SELECT data FROM desktop WHERE id=1", [], |r| r.get(0))
            .optional()
    }
    pub fn save_desktop(&self, data: String) -> rusqlite::Result<usize> {
        self.0
            .execute("INSERT OR REPLACE INTO desktop VALUES(1,?)", [data])
    }
    pub fn companion(&self) -> rusqlite::Result<Option<(String, String)>> {
        use rusqlite::OptionalExtension;
        self.0
            .query_row(
                "SELECT name,instruction FROM companion WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }
    pub fn save_companion(&self, name: &str, instruction: &str) -> rusqlite::Result<usize> {
        self.0.execute(
            "INSERT OR REPLACE INTO companion VALUES(1,?,?)",
            [name, instruction],
        )
    }
    pub fn close_mode(&self) -> CloseMode {
        let key = self.0.query_row(
            "SELECT close_mode FROM window_settings WHERE id=1",
            [],
            |r| r.get::<_, String>(0),
        );
        match key.as_deref() {
            Ok("exit") => CloseMode::Exit,
            Ok("avatar") => CloseMode::KeepAvatar,
            _ => CloseMode::Tray,
        }
    }
    pub fn set_close_mode(&self, mode: CloseMode) -> rusqlite::Result<usize> {
        let key = match mode {
            CloseMode::Tray => "tray",
            CloseMode::Exit => "exit",
            CloseMode::KeepAvatar => "avatar",
        };
        self.0
            .execute("INSERT OR REPLACE INTO window_settings VALUES(1,?)", [key])
    }
    pub fn preferences(&self) -> (i16, bool, bool) {
        self.0
            .query_row(
                "SELECT scale,collapsed,reactions FROM preferences WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or_default()
    }
    pub fn configure(&self, scale: i16, collapsed: bool, react: bool) -> rusqlite::Result<usize> {
        self.0.execute(
            "INSERT OR REPLACE INTO preferences VALUES(1,?,?,?)",
            params![scale, collapsed, react],
        )
    }
    pub fn list(&self) -> rusqlite::Result<Vec<(i64, String, i64, usize)>> {
        let mut stmt = self
            .0
            .prepare("SELECT id,title,CAST(touched AS INTEGER),2*json_array_length(turns) FROM chats ORDER BY touched DESC,id DESC")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }
    pub fn load(&self, id: i64) -> Result<Chat, String> {
        let (title, raw, draft): (String, String, String) = self
            .0
            .query_row(
                "SELECT title,turns,draft FROM chats WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?;
        Ok(Chat {
            id,
            title,
            turns: serde_json::from_str(&raw).map_err(|e| e.to_string())?,
            draft,
        })
    }
    pub fn save(&self, c: &mut Chat) -> rusqlite::Result<()> {
        if c.id == 0 && c.turns.is_empty() && c.draft.is_empty() && c.title.is_empty() {
            return Ok(());
        }
        let raw = serde_json::to_string(&c.turns)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        self.0.execute("INSERT INTO chats VALUES(NULLIF(?1,0),?2,?3,?4,unixepoch('subsec')*1000)
        ON CONFLICT(id) DO UPDATE SET title=excluded.title,turns=excluded.turns,draft=excluded.draft,touched=CASE WHEN chats.turns<>excluded.turns THEN excluded.touched ELSE chats.touched END",
            params![c.id,c.name(),raw,c.draft])?;
        if c.id == 0 {
            c.id = self.0.last_insert_rowid()
        }
        Ok(())
    }
    pub fn rename(&self, id: i64, title: &str) -> Result<(), String> {
        let title = title.trim();
        if title.is_empty() {
            return Err("Введите название".into());
        }
        let changed = self.0
            .execute("UPDATE chats SET title=? WHERE id=?", params![title, id])
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("Чат не найден".into());
        }
        Ok(())
    }
    pub fn delete(&self, id: i64) -> rusqlite::Result<()> {
        self.0.execute("DELETE FROM chats WHERE id=?", [id])?;
        Ok(())
    }
}
#[test]
fn legacy_explanation_stays_out_of_reasoning() {
    let turn: Turn = serde_json::from_value(serde_json::json!({
        "question":"Q", "answer":"A", "profile":null, "elapsed_ms":700,
        "explanation":"Старое пояснение"
    })).unwrap();
    assert!(turn.reasoning.is_empty());
    let saved = serde_json::to_value(turn).unwrap();
    assert_eq!(saved["explanation"], "Старое пояснение");
    assert!(saved.get("reasoning").is_none());
}

#[test]
fn token_counts_survive_old_and_new_history() {
    let mut turn: Turn = serde_json::from_value(serde_json::json!({
        "question":"Тест", "answer":"Ответ", "profile":null, "elapsed_ms":700, "tokens":345
    })).unwrap();
    assert_eq!(turn.usage.total, Some(345));
    assert_eq!(turn.usage.reasoning, None);
    turn.usage.reasoning = Some(332);
    turn.reasoning = "Пояснение".into();
    turn.reasoning_ms = Some(1500);
    let saved = serde_json::to_value(&turn).unwrap();
    assert_eq!(saved["tokens"], 345);
    assert_eq!(saved["reasoning_tokens"], 332);
    let restored = serde_json::from_value::<Turn>(saved).unwrap();
    assert_eq!(restored.usage, turn.usage);
    assert_eq!(restored.reasoning, turn.reasoning);
    assert_eq!(restored.reasoning_ms, turn.reasoning_ms);
}

#[test]
fn round_trip() {
    let db = Store::init(Connection::open_in_memory().unwrap()).unwrap();
    assert_eq!(db.companion().unwrap(), None);
    db.save_companion("Мира", "Пиши коротко.\nОбращайся на ты.")
        .unwrap();
    assert_eq!(
        db.companion().unwrap(),
        Some(("Мира".into(), "Пиши коротко.\nОбращайся на ты.".into()))
    );
    assert_eq!(db.close_mode(), CloseMode::Tray);
    for mode in CloseMode::ALL {
        db.set_close_mode(mode).unwrap();
        assert_eq!(db.close_mode(), mode);
    }
    db.configure(2, true, false).unwrap();
    assert!(!db.smile().unwrap());
    db.set_smile(true).unwrap();
    assert!(db.smile().unwrap());
    assert_eq!(db.preferences(), (2, true, false));
    let p = Profile {
        name: "А".into(),
        ..Default::default()
    };
    let mut c = Chat {
        turns: vec![Turn {
            question: "Привет 🐈".into(),
            answer: "Ответ".into(),
            reasoning: "Пояснение".into(),
            profile: Some(p.clone()),
            ..Default::default()
        }],
        ..Default::default()
    };
    db.save(&mut c).unwrap();
    let c = db.load(c.id).unwrap();
    assert_eq!(c.title, "Привет 🐈");
    assert_eq!(c.context(&p, None), vec![("Привет 🐈".into(), "Ответ".into())]);
    assert!(c.context(&Profile::default(), None).is_empty());
    db.rename(c.id, "  Тест  ").unwrap();
    assert!(db.rename(c.id, "  ").is_err());
    let rows = db.list().unwrap();
    assert_eq!(rows[0].1, "Тест");
    assert!(rows[0].2 > 0);
    assert_eq!(rows[0].3, 2);
    assert_eq!(db.load(c.id).unwrap().turns[0].answer, "Ответ");
    db.delete(c.id).unwrap();
    assert!(db.rename(c.id, "Тест").is_err());
    assert!(db.list().unwrap().is_empty());
}

#[test]
fn restart_and_separate_dialogs() {
    let file = std::env::temp_dir().join(format!("ai-mate-history-{}.sqlite3", std::process::id()));
    assert!(!file.exists());
    let open = || Store::init(Connection::open(&file).unwrap()).unwrap();
    let mut first = Chat {
        draft: "Черновик".into(),
        ..Default::default()
    };
    let mut second = Chat {
        title: "Второй".into(),
        ..Default::default()
    };
    {
        let store = open();
        store.save(&mut first).unwrap();
        store.save(&mut second).unwrap();
        store.rename(first.id, "Планы").unwrap();
        store.configure(4, false, true).unwrap();
        store.set_close_mode(CloseMode::KeepAvatar).unwrap();
    }
    let store = open();
    assert_eq!(store.preferences(), (4, false, true));
    assert_eq!(store.close_mode(), CloseMode::KeepAvatar);
    assert_eq!(store.load(first.id).unwrap().draft, "Черновик");
    assert_eq!(store.load(first.id).unwrap().title, "Планы");
    assert!(store.load(second.id).unwrap().draft.is_empty());
    assert_eq!(store.list().unwrap().len(), 2);
    store.delete(first.id).unwrap();
    let rows = store.list().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].0, rows[0].1.as_str()), (second.id, "Второй"));
    drop(store);
    std::fs::remove_file(file).unwrap();
}
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum CloseMode {
    #[default]
    Tray,
    Exit,
    KeepAvatar,
}
impl CloseMode {
    pub const ALL: [Self; 3] = [Self::Tray, Self::Exit, Self::KeepAvatar];
    pub fn description(self) -> &'static str {
        match self {
            Self::Tray => "Окно скроется. Чат и персонаж продолжат работать.",
            Self::Exit => "Клиент, персонаж и редактор сцены закроются.",
            Self::KeepAvatar => "Клиент закроется. Персонаж останется на рабочем столе.",
        }
    }
}
impl std::fmt::Display for CloseMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Tray => "Сворачивать в трей",
            Self::Exit => "Закрывать вместе с персонажем",
            Self::KeepAvatar => "Оставлять только персонажа",
        })
    }
}

#[test]
fn opening_does_not_promote_chat() {
    let db = Store::init(Connection::open_in_memory().unwrap()).unwrap();
    let mut c = Chat {
        draft: "one".into(),
        ..Default::default()
    };
    db.save(&mut c).unwrap();
    db.0.execute("UPDATE chats SET touched=1", []).unwrap();
    db.save(&mut c).unwrap();
    assert_eq!(
        db.0.query_row("SELECT touched FROM chats", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}
