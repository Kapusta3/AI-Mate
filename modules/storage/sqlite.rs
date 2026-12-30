use super::{Chat, CloseMode};
#[cfg(test)]
use ai_mate_core::{history::Turn, provider::Profile};
use mate_contracts::activity::ApprovalMode;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

pub struct Store(Connection);
impl Store {
    fn path() -> Result<std::path::PathBuf, String> {
        ai_mate_core::connections::path()
            .map(|p| p.with_file_name("history.sqlite3"))
            .ok_or_else(|| "Нет папки данных".into())
    }

    // Only the client initializes the schema, and only on first open.
    pub fn open() -> Result<Self, String> {
        let path = Self::path()?;
        std::fs::create_dir_all(path.parent().ok_or("Нет папки данных")?).map_err(super::err)?;
        let db = Connection::open(path).map_err(super::err)?;
        Self::require_writable(&db)?;
        Self::init(db).map_err(super::err)
    }

    fn require_writable(db: &Connection) -> Result<(), String> {
        if db
            .is_readonly(rusqlite::DatabaseName::Main)
            .map_err(super::err)?
        {
            return Err("История доступна только для чтения".into());
        }
        Ok(())
    }

    pub(super) fn reopen() -> Result<Self, String> {
        let db = Self::existing(OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Self::require_writable(&db.0)?;
        db.0.pragma_update(None, "foreign_keys", true)
            .map_err(super::err)?;
        Ok(db)
    }

    pub fn read_only() -> Result<Self, String> {
        Self::existing(OpenFlags::SQLITE_OPEN_READ_ONLY)
    }

    fn existing(flags: OpenFlags) -> Result<Self, String> {
        let db = Connection::open_with_flags(Self::path()?, flags).map_err(super::err)?;
        db.prepare("SELECT id FROM chats LIMIT 0")
            .map_err(super::err)?;
        Ok(Self(db))
    }

    fn init(db: Connection) -> rusqlite::Result<Self> {
        db.pragma_update(None, "foreign_keys", true)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS avatar_settings(id INTEGER PRIMARY KEY, smile BOOLEAN NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS window_settings(id INTEGER PRIMARY KEY, close_mode TEXT NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY, scale INTEGER NOT NULL, collapsed BOOLEAN NOT NULL, reactions BOOLEAN NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS chats(id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, turns TEXT NOT NULL, draft TEXT NOT NULL, touched INTEGER NOT NULL);")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS chat_approvals(
            chat_id INTEGER PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
            mode TEXT NOT NULL CHECK(mode IN ('request','auto','full'))
        )",
        )?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS companion(id INTEGER PRIMARY KEY,name TEXT NOT NULL,instruction TEXT NOT NULL)")?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS desktop(id INTEGER PRIMARY KEY,data TEXT NOT NULL)",
        )?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS general_settings(id INTEGER PRIMARY KEY,data TEXT NOT NULL)")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS companion_visibility(id INTEGER PRIMARY KEY, hidden BOOLEAN NOT NULL)")?;
        Ok(Self(db))
    }
    pub fn general(&self) -> Option<String> {
        self.try_general().ok().flatten()
    }

    pub fn try_general(&self) -> rusqlite::Result<Option<String>> {
        self.0
            .query_row("SELECT data FROM general_settings WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()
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
        self.0
            .query_row("SELECT data FROM desktop WHERE id=1", [], |r| r.get(0))
            .optional()
    }
    pub fn save_desktop(&self, data: String) -> rusqlite::Result<usize> {
        self.0
            .execute("INSERT OR REPLACE INTO desktop VALUES(1,?)", [data])
    }
    pub fn companion(&self) -> rusqlite::Result<Option<(String, String)>> {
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
    pub fn approval_mode(&self, id: i64) -> rusqlite::Result<ApprovalMode> {
        let mode = self
            .0
            .query_row(
                "SELECT mode FROM chat_approvals WHERE chat_id=?",
                [id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(match mode.as_deref() {
            Some("full") => ApprovalMode::Full,
            Some("auto") => ApprovalMode::Auto,
            _ => ApprovalMode::Request,
        })
    }

    pub fn set_approval_mode(
        &self,
        id: i64,
        mode: ApprovalMode,
        draft: &str,
    ) -> rusqlite::Result<i64> {
        let tx = self.0.unchecked_transaction()?;
        // A new composer has no ID yet. Never share a permission across blank chats.
        let id = if id == 0 {
            tx.execute(
                "INSERT INTO chats(title,turns,draft,touched)
                VALUES('', '[]', ?, unixepoch('subsec')*1000)",
                [draft],
            )?;
            tx.last_insert_rowid()
        } else {
            id
        };
        let value = match mode {
            ApprovalMode::Request => "request",
            ApprovalMode::Auto => "auto",
            ApprovalMode::Full => "full",
        };
        tx.execute(
            "INSERT INTO chat_approvals(chat_id,mode) VALUES(?,?)
            ON CONFLICT(chat_id) DO UPDATE SET mode=excluded.mode",
            params![id, value],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn list(&self) -> rusqlite::Result<Vec<(i64, String, i64, usize)>> {
        let mut stmt = self
            .0
            .prepare("SELECT id,COALESCE(NULLIF(title,''),'Новый диалог'),CAST(touched AS INTEGER),2*json_array_length(turns) FROM chats ORDER BY touched DESC,id DESC")?;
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
            params![c.id,if c.turns.is_empty() { c.title.clone() } else { c.name() },raw,c.draft])?;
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
        let changed = self
            .0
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
    assert_eq!(
        c.context(&p, None),
        vec![("Привет 🐈".into(), "Ответ".into())]
    );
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
fn approval_modes_survive_restart_and_belong_only_to_their_chats() {
    let file = std::env::temp_dir().join(format!("ai-mate-{}.sqlite3", uuid::Uuid::new_v4()));
    let open = || Store::init(Connection::open(&file).unwrap()).unwrap();
    let (first, second) = {
        let db = open();
        let first = db
            .set_approval_mode(0, ApprovalMode::Full, "Черновик")
            .unwrap();
        let second = db.set_approval_mode(0, ApprovalMode::Auto, "").unwrap();
        assert_ne!(first, second);
        assert_eq!(db.list().unwrap()[0].1, "Новый диалог");
        db.rename(second, "Задачи").unwrap();
        (first, second)
    };
    {
        let db = open();
        assert_eq!(db.approval_mode(0).unwrap(), ApprovalMode::Request);
        assert_eq!(db.approval_mode(first).unwrap(), ApprovalMode::Full);
        assert_eq!(db.approval_mode(second).unwrap(), ApprovalMode::Auto);
        let mut chat = db.load(first).unwrap();
        assert_eq!(chat.draft, "Черновик");
        chat.draft.clear();
        chat.turns.push(Turn {
            question: "Тема чата".into(),
            ..Default::default()
        });
        db.save(&mut chat).unwrap();
        assert_eq!(db.load(first).unwrap().title, "Тема чата");
        db.set_approval_mode(second, ApprovalMode::Request, "")
            .unwrap();
    }
    let db = open();
    assert_eq!(db.load(second).unwrap().title, "Задачи");
    assert_eq!(db.approval_mode(second).unwrap(), ApprovalMode::Request);
    assert_eq!(db.approval_mode(first).unwrap(), ApprovalMode::Full);
    db.delete(first).unwrap();
    assert_eq!(db.approval_mode(first).unwrap(), ApprovalMode::Request);
    assert!(db.set_approval_mode(first, ApprovalMode::Full, "").is_err());
    assert_eq!(db.list().unwrap().len(), 1);
    drop(db);
    std::fs::remove_file(file).unwrap();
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
    assert_eq!(
        store.approval_mode(first.id).unwrap(),
        ApprovalMode::Request
    );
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
