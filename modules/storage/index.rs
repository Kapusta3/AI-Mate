use super::{err, Result};
use ai_mate_core::connections;
use std::{fs, path::Path};

pub fn search(g: &mate_contracts::General, q: &str, rebuild: bool) -> Result<Vec<String>> {
    if super::Store::temporary() {
        return Err(
            "Во временном режиме локальный индекс отключён. Доступны поиск Windows и Everything."
                .into(),
        );
    }
    let file = connections::path()
        .ok_or("Нет папки данных")?
        .with_file_name("file-index.sqlite3");
    let mut db = rusqlite::Connection::open(file).map_err(err)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS paths(name TEXT,path TEXT);CREATE TABLE IF NOT EXISTS scope(folder TEXT,excluded TEXT)").map_err(err)?;
    if rebuild {
        let root = Path::new(g.folder.trim());
        if !root.is_absolute() || !root.is_dir() {
            return Err("Выберите существующую папку для индексации".into());
        }
        let excluded = g
            .exclude
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| root.join(s).to_string_lossy().to_lowercase())
            .collect::<Vec<_>>();
        let tx = db.transaction().map_err(err)?;
        tx.execute_batch("DELETE FROM paths;DELETE FROM scope")
            .map_err(err)?;
        tx.execute("INSERT INTO scope VALUES(?,?)", [&g.folder, &g.exclude])
            .map_err(err)?;
        let mut stack = vec![root.to_owned()];
        let mut count = 0;
        {
            use std::os::windows::fs::MetadataExt;
            let mut insert = tx.prepare("INSERT INTO paths VALUES(?,?)").map_err(err)?;
            while let Some(dir) = stack.pop() {
                if excluded
                    .iter()
                    .any(|e| Path::new(&dir.to_string_lossy().to_lowercase()).starts_with(e))
                {
                    continue;
                }
                let Ok(entries) = fs::read_dir(dir) else {
                    continue;
                };
                for item in entries.flatten() {
                    let Ok(m) = item.metadata() else { continue };
                    if m.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                    if m.is_dir() {
                        stack.push(item.path())
                    } else {
                        insert
                            .execute([
                                item.file_name().to_string_lossy().to_lowercase(),
                                item.path().display().to_string(),
                            ])
                            .map_err(err)?;
                        count += 1
                    }
                }
            }
        }
        tx.commit().map_err(err)?;
        return Ok(vec![format!("Проиндексировано файлов: {count}")]);
    }
    if db
        .query_row(
            "SELECT 1 FROM scope WHERE folder=? AND excluded=?",
            [&g.folder, &g.exclude],
            |_| Ok(()),
        )
        .is_err()
    {
        return Err("Сначала перестройте индекс для выбранной папки".into());
    }
    let mut stmt = db
        .prepare("SELECT path FROM paths WHERE instr(name,?)>0 LIMIT 100")
        .map_err(err)?;
    let mut rows = stmt
        .query_map([q.to_lowercase()], |r| r.get(0))
        .map_err(err)?
        .collect::<rusqlite::Result<Vec<String>>>()
        .map_err(err)?;
    if rows.is_empty() {
        rows.push("Файлы не найдены".into())
    }
    Ok(rows)
}
