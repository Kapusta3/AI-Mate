use ai_mate_core::history::{Chat, CloseMode, Turn};
use mate_contracts::activity::ApprovalMode;
use mate_storage::Store;
use std::fs;

#[test]
fn unavailable_history_stays_in_memory_and_never_replaces_the_original() {
    // Each integration-test executable has its own environment and storage choice.
    let dir = std::env::temp_dir().join(format!("mate-session-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let app = dir.join("AI Mate");
    fs::create_dir(&app).unwrap();
    std::env::set_var("APPDATA", &dir);
    let path = app.join("history.sqlite3");
    fs::write(&path, b"unreadable sqlite file").unwrap();
    let a = Store::open().unwrap();
    assert!(Store::temporary());
    assert!(mate_storage::search(&Default::default(), "test", false).is_err());
    assert!(!app.join("file-index.sqlite3").exists());
    assert_eq!(fs::read(&path).unwrap(), b"unreadable sqlite file");
    fs::rename(&path, app.join("original")).unwrap();
    let id = a.set_approval_mode(0, ApprovalMode::Auto, "draft").unwrap();
    let b = Store::open().unwrap();
    assert!(Store::temporary());
    assert_eq!(b.approval_mode(id).unwrap(), ApprovalMode::Auto);
    let mut chat = b.load(id).unwrap();
    assert_eq!(chat.draft, "draft");
    chat.turns.push(Turn {
        question: "hello".into(),
        answer: "hi".into(),
        ..Default::default()
    });
    b.save(&mut chat).unwrap();
    assert_eq!(a.list().unwrap()[0].1, "hello");
    assert_eq!(a.list().unwrap()[0].3, 2);
    a.rename(id, "test").unwrap();
    assert_eq!(b.load(id).unwrap().title, "test");
    a.set_close_mode(CloseMode::Exit).unwrap();
    assert_eq!(b.close_mode(), CloseMode::Exit);
    a.configure(3, true, true).unwrap();
    assert_eq!(b.preferences(), (3, true, true));
    b.save_general("settings".into()).unwrap();
    assert_eq!(a.general().as_deref(), Some("settings"));
    a.delete(id).unwrap();
    assert_eq!(a.approval_mode(id).unwrap(), ApprovalMode::Request);
    assert!(b.save(&mut chat).is_err());
    let mut other = Chat {
        draft: "new".into(),
        ..Default::default()
    };
    a.save(&mut other).unwrap();
    assert_ne!(other.id, id);
    assert!(!path.exists());
    fs::remove_file(app.join("original")).unwrap();
    fs::remove_dir(app).unwrap();
    fs::remove_dir(dir).unwrap();
}
