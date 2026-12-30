#![cfg(feature = "sqlite")]
use ai_mate_core::history::Chat;
use mate_storage::Store;
use std::fs;

#[test]
fn failed_reopen_does_not_mix_disk_and_session_chat_ids() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::env::set_var("APPDATA", &dir);
    let path = dir.join("AI Mate/history.sqlite3");
    let mut chat = Chat {
        draft: "first".into(),
        ..Default::default()
    };
    Store::open().unwrap().save(&mut chat).unwrap();
    assert!(!Store::temporary());
    let backup = path.with_extension("before");
    fs::rename(&path, &backup).unwrap();
    assert!(Store::open().is_err());
    assert!(mate_storage::PersistentStore::read_only().is_err());
    assert!(!path.exists());
    fs::write(&path, b"broken profile").unwrap();
    assert!(Store::open().is_err());
    assert!(!Store::temporary());
    fs::remove_file(&path).unwrap();
    fs::rename(&backup, &path).unwrap();
    assert_eq!(Store::open().unwrap().load(chat.id).unwrap().draft, "first");
    let reader = mate_storage::PersistentStore::read_only().unwrap();
    assert_eq!(reader.load(chat.id).unwrap().draft, "first");
    assert!(reader.delete(chat.id).is_err());
    drop(reader);
    fs::remove_dir_all(dir).unwrap();
}
