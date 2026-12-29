use super::*;
fn data() -> Result<Data> {
    let s = Store::open()?.desktop().map_err(err)?;
    serde_json::from_str(s.as_deref().unwrap_or("{}")).map_err(err)
}
fn label(kind: &str, s: &str) -> String {
    if matches!(kind, "timers" | "reminders") {
        let (ts, text) = s.split_once(' ').unwrap_or((s, ""));
        if let Some(at) = ts
            .parse()
            .ok()
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        {
            return format!(
                "{} {text}",
                at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S")
            );
        }
    }
    s.to_owned()
}
pub fn list(kind: &str) -> Result<String> {
    if !matches!(kind, "notes" | "tasks" | "events" | "reminders" | "timers") {
        return Err("Уточните вид записей".into());
    }
    let values = data()?.entries(kind);
    Ok(json!(values
        .iter()
        .enumerate()
        .rev()
        .take(100)
        .map(|(i, s)| json!({"id":i+1,"text":label(kind,s)}))
        .collect::<Vec<_>>())
    .to_string())
}
pub fn prepare(name: &str, arg: &str) -> Result<(BoardAction, String)> {
    let (kind, index, value) = match name {
        "add_task" => ("tasks", None, Some(arg)),
        "add_note" => ("notes", None, Some(arg)),
        "add_event" => ("events", None, Some(arg)),
        _ => {
            let mut parts = arg.splitn(3, ' ');
            let kind = parts.next().unwrap_or("");
            let n = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .ok_or("Нужен номер из list_items")?;
            let value = parts.next().map(str::trim).filter(|v| !v.is_empty());
            if value.is_some() != (name == "edit_item") {
                return Err("Проверьте параметры записи".into());
            }
            (kind, Some(n), value)
        }
    };
    let before = if let Some(i) = index {
        Some(
            data()?
                .entries(kind)
                .get(i)
                .ok_or("Запись не найдена")?
                .clone(),
        )
    } else {
        None
    };
    let mut cmd = BoardAction {
        kind: kind.into(),
        index,
        before,
        value: value.map(str::to_string),
        at: 0,
    };
    if let Some(text) = value {
        match kind {
            "events" => {
                let (day, title) = text.split_once(' ').ok_or("Укажите дату и название")?;
                if title.trim().is_empty()
                    || day.len() != 10
                    || chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_err()
                {
                    return Err("Формат события — YYYY-MM-DD текст".into());
                }
            }
            "reminders" => {
                (cmd.at, cmd.value) = local::schedule("remind", text)?;
            }
            "notes" | "tasks" => {}
            _ => return Err("Этот вид записи нельзя изменить".into()),
        }
    }
    let mut detail = match kind {
        "tasks" => "Задача",
        "notes" => "Заметка",
        "events" => "Событие",
        "reminders" => "Напоминание",
        _ => "Таймер",
    }
    .to_owned();
    if let Some(old) = cmd.before.as_deref() {
        detail += &format!("\n{}", label(kind, old))
    }
    if let Some(new) = value {
        detail += &format!("\n→ {new}")
    }
    Ok((cmd, detail))
}
