type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn files(root: &std::path::Path) -> Result<serde_json::Value> {
    let dir = root.join("desktop/widgets");
    let mut files = std::collections::BTreeMap::new();
    for folder in [&dir, &dir.join("custom")] {
        if !folder.exists() {
            continue;
        }
        for item in std::fs::read_dir(folder).map_err(err)?.flatten() {
            let path = item.path();
            let kind = path.extension().and_then(|v| v.to_str());
            if !(kind == Some("js") || (folder != &dir && kind == Some("json")))
                || !item.file_type().is_ok_and(|t| t.is_file())
                || !item.metadata().is_ok_and(|m| m.len() <= 256 * 1024)
            {
                continue;
            }
            if let Ok(source) = std::fs::read_to_string(&path) {
                let key = path.strip_prefix(&dir).map_err(err)?;
                files.insert(key.to_string_lossy().replace('\\', "/"), source);
            }
        }
    }
    Ok(serde_json::json!(files))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Card {
    title: String,
    body: String,
    kind: String,
    date: String,
    icon: String,
    #[serde(default)]
    goal: u32,
    #[serde(default)]
    current: u32,
}

pub fn save_card(root: &std::path::Path, id: &str, text: &str) -> Result<()> {
    write_card(&root.join("desktop/widgets/custom"), id, text)
}

fn write_card(dir: &std::path::Path, id: &str, text: &str) -> Result<()> {
    use std::fs;
    let card: Card = serde_json::from_str(text).map_err(err)?;
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        || text.len() > 8192
        || card.title.trim().is_empty()
        || !matches!(
            card.kind.as_str(),
            "text" | "countdown" | "clock" | "progress"
        )
        || (card.kind == "countdown"
            && chrono::NaiveDate::parse_from_str(&card.date, "%Y-%m-%d").is_err())
        || (card.kind == "progress" && card.goal == 0)
    {
        return Err("Проверьте параметры виджета".into());
    }
    fs::create_dir_all(dir).map_err(err)?;
    let tmp = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    let file = dir.join(format!("{id}.json"));
    let data = serde_json::to_vec_pretty(&card).map_err(err)?;
    fs::write(&tmp, data)
        .and_then(|_| fs::rename(&tmp, file))
        .map_err(|e| {
            let _ = fs::remove_file(tmp);
            err(e)
        })
}

#[test]
fn builder_only_writes_valid_cards() {
    let dir = std::env::temp_dir().join(format!("widget-{}", uuid::Uuid::new_v4()));
    let card =
        r#"{"title":"В отпуск","body":"Июнь","icon":"*","kind":"countdown","date":"2027-06-01"}"#;
    assert!(write_card(&dir, "../escape", card).is_err());
    assert!(write_card(&dir, "one.js", card).is_err());
    assert!(write_card(&dir, "one", &card.replace("06-01", "02-30")).is_err());
    write_card(&dir, "one", card).unwrap();
    write_card(&dir, "one", &card.replace("Июнь", "Лето")).unwrap();
    let path = dir.join("one.json");
    assert!(std::fs::read_to_string(&path).unwrap().contains("Лето"));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
