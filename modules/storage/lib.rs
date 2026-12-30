//! One storage choice per client lifetime. A failed open must never redirect
//! a later save to the original database with a temporary chat ID.
use ai_mate_core::history::{Chat, CloseMode};
use mate_contracts::activity::ApprovalMode;
use std::sync::{LazyLock, Mutex, OnceLock};
mod session;
#[cfg(feature = "sqlite")]
mod sqlite;
#[cfg(feature = "sqlite")]
pub use sqlite::Store as PersistentStore;

#[cfg(feature = "sqlite")]
mod index;
#[cfg(feature = "sqlite")]
pub use index::search;
#[cfg(not(feature = "sqlite"))]
pub fn search(_: &mate_contracts::General, _: &str, _: bool) -> Result<Vec<String>> {
    Err("Локальный индекс требует SQLite. Доступны поиск Windows и Everything.".into())
}

type Result<T> = std::result::Result<T, String>;
type Summary = (i64, String, i64, usize);
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

static SESSION: LazyLock<Mutex<session::Session>> = LazyLock::new(Default::default);
static TEMPORARY: OnceLock<bool> = OnceLock::new();

pub struct Store {
    #[cfg(feature = "sqlite")]
    db: Option<PersistentStore>,
}

impl Store {
    pub fn open() -> Result<Self> {
        #[cfg(feature = "sqlite")]
        {
            let mut first = None;
            let temporary = TEMPORARY.get_or_init(|| {
                first = PersistentStore::open().ok();
                first.is_none()
            });
            let db = if *temporary {
                None
            } else {
                Some(match first {
                    Some(db) => db,
                    None => PersistentStore::reopen()?,
                })
            };
            Ok(Self { db })
        }
        #[cfg(not(feature = "sqlite"))]
        Ok(Self {})
    }

    pub fn temporary() -> bool {
        !cfg!(feature = "sqlite") || TEMPORARY.get() == Some(&true)
    }

    pub fn general(&self) -> Option<String> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.general();
        }
        SESSION.lock().ok()?.general.clone()
    }
    pub fn disabled_by_client(&self) -> bool {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.disabled_by_client();
        }
        SESSION.lock().map(|s| s.disabled).unwrap_or(true)
    }
    pub fn close_mode(&self) -> CloseMode {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.close_mode();
        }
        SESSION.lock().map(|s| s.close).unwrap_or_default()
    }
    pub fn preferences(&self) -> (i16, bool, bool) {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.preferences();
        }
        SESSION.lock().map(|s| s.preferences).unwrap_or_default()
    }
    pub fn save_general(&self, s: String) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.save_general(s).map_err(err);
        }
        SESSION.lock().map_err(err)?.general = Some(s);
        Ok(1)
    }
    pub fn set_disabled(&self, hidden: bool) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.set_disabled(hidden).map_err(err);
        }
        SESSION.lock().map_err(err)?.disabled = hidden;
        Ok(1)
    }
    pub fn smile(&self) -> Result<bool> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.smile().map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.smile)
    }
    pub fn set_smile(&self, enabled: bool) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.set_smile(enabled).map_err(err);
        }
        SESSION.lock().map_err(err)?.smile = enabled;
        Ok(1)
    }
    pub fn desktop(&self) -> Result<Option<String>> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.desktop().map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.desktop.clone())
    }
    pub fn save_desktop(&self, data: String) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.save_desktop(data).map_err(err);
        }
        SESSION.lock().map_err(err)?.desktop = Some(data);
        Ok(1)
    }
    pub fn companion(&self) -> Result<Option<(String, String)>> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.companion().map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.companion.clone())
    }
    pub fn save_companion(&self, name: &str, instruction: &str) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.save_companion(name, instruction).map_err(err);
        }
        SESSION.lock().map_err(err)?.companion = Some((name.into(), instruction.into()));
        Ok(1)
    }
    pub fn set_close_mode(&self, mode: CloseMode) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.set_close_mode(mode).map_err(err);
        }
        SESSION.lock().map_err(err)?.close = mode;
        Ok(1)
    }
    pub fn configure(&self, scale: i16, collapsed: bool, react: bool) -> Result<usize> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.configure(scale, collapsed, react).map_err(err);
        }
        SESSION.lock().map_err(err)?.preferences = (scale, collapsed, react);
        Ok(1)
    }
    pub fn approval_mode(&self, id: i64) -> Result<ApprovalMode> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.approval_mode(id).map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.approval_mode(id))
    }
    pub fn set_approval_mode(&self, id: i64, mode: ApprovalMode, draft: &str) -> Result<i64> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.set_approval_mode(id, mode, draft).map_err(err);
        }
        SESSION
            .lock()
            .map_err(err)?
            .set_approval_mode(id, mode, draft)
    }
    pub fn list(&self) -> Result<Vec<Summary>> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.list().map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.list())
    }
    pub fn load(&self, id: i64) -> Result<Chat> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.load(id).map_err(err);
        }
        SESSION.lock().map_err(err)?.load(id)
    }
    pub fn save(&self, c: &mut Chat) -> Result<()> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.save(c).map_err(err);
        }
        SESSION.lock().map_err(err)?.save(c)
    }
    pub fn rename(&self, id: i64, title: &str) -> Result<()> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.rename(id, title).map_err(err);
        }
        SESSION.lock().map_err(err)?.rename(id, title)
    }
    pub fn delete(&self, id: i64) -> Result<()> {
        #[cfg(feature = "sqlite")]
        if let Some(db) = &self.db {
            return db.delete(id).map_err(err);
        }
        Ok(SESSION.lock().map_err(err)?.delete(id))
    }
}
