use super::*;
use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::Read;
use std::path::Path;

pub fn schedule(kind: &str, arg: &str) -> Result<(i64, Option<String>)> {
    let now = Local::now().timestamp();
    if kind == "timer" {
        let delay = arg
            .parse::<i64>()
            .ok()
            .filter(|v| (1..=604800).contains(v))
            .ok_or("Таймер от секунды до недели")?;
        return Ok((now + delay, None));
    }
    let time = arg
        .get(..16)
        .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").ok())
        .and_then(|dt| Local.from_local_datetime(&dt).single())
        .ok_or("Нужна однозначная местная дата YYYY-MM-DD HH:MM")?;
    let text = arg
        .get(16..)
        .and_then(|s| s.strip_prefix(' '))
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 600)
        .ok_or("Нет текста напоминания или он слишком длинный")?;
    if time.timestamp() <= now {
        return Err("Время уже прошло".into());
    }
    Ok((time.timestamp(), Some(text.into())))
}

fn safe_path(g: &General, arg: &str) -> Result<std::path::PathBuf> {
    use std::path::{Component, Prefix};
    let full = g.tools.mode == ApprovalMode::Full;
    let requested = Path::new(arg);
    let home = std::env::var_os("USERPROFILE").unwrap_or_default();
    let folder = if full && g.folder.trim().is_empty() {
        Path::new(&home)
    } else {
        Path::new(g.folder.trim())
    };
    let absolute = full && requested.is_absolute();
    let base = if absolute {
        match requested.components().next() {
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)) => &arg[..3],
            _ => return Err("Нужен путь на локальном диске".into()),
        }
    } else {
        folder.to_str().ok_or("Неверная папка")?
    };
    let folder = Path::new(base);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err("Выберите папку поиска".into());
    }
    let root = folder.canonicalize().map_err(err)?;
    if arg == "." {
        return Ok(root);
    }
    let relative = requested.strip_prefix(folder).unwrap_or(requested);
    if relative
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
        || relative.to_string_lossy().contains(':')
    {
        return Err("Путь вне папки поиска".into());
    }
    let path = root.join(relative).canonicalize().map_err(err)?;
    let folded = path.to_string_lossy().to_lowercase();
    if !path.starts_with(&root)
        || g.exclude
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .any(|s| {
                let p = Path::new(g.folder.trim()).join(s);
                let excluded = p.canonicalize().unwrap_or(p);
                Path::new(&folded).starts_with(excluded.to_string_lossy().to_lowercase())
            })
    {
        return Err("Файл вне разрешённой папки или исключён".into());
    }
    Ok(path)
}
fn read_file(g: &General, arg: &str) -> Result<String> {
    let path = safe_path(g, arg)?;
    if !path.is_file()
        || (g.tools.mode != ApprovalMode::Full
            && !matches!(
                path.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "txt"
                    | "md"
                    | "csv"
                    | "json"
                    | "xml"
                    | "html"
                    | "css"
                    | "js"
                    | "ts"
                    | "rs"
                    | "toml"
                    | "py"
                    | "log"
                    | "yaml"
                    | "yml"
                    | "cpp"
                    | "h"
                    | "cs"
                    | "sql"
            ))
    {
        return Err("Доступны только текстовые файлы".into());
    }
    let mut text = String::new();
    fs::File::open(path)
        .map_err(err)?
        .take(262145)
        .read_to_string(&mut text)
        .map_err(|_| "Нужен текст UTF-8")?;
    if text.len() > 262144 || text.contains('\0') {
        return Err("Нужен текст до 256 КБ".into());
    }
    Ok(text)
}
fn files(name: &str, arg: &str, g: &General) -> Result<String> {
    use std::os::windows::fs::MetadataExt;
    if name == "write_file" {
        use std::io::Write;
        let (file, body) = arg.split_once('|').ok_or("Укажите имя и текст через |")?;
        let requested = Path::new(file.trim());
        let (root, file) = if g.tools.mode == ApprovalMode::Full && requested.is_absolute() {
            let parent = requested
                .parent()
                .and_then(Path::to_str)
                .ok_or("Неверная папка")?;
            (
                safe_path(g, parent)?,
                requested
                    .file_name()
                    .and_then(|v| v.to_str())
                    .ok_or("Неверное имя")?,
            )
        } else {
            (safe_path(g, ".")?, file.trim())
        };
        if !file.ends_with(".txt") && !file.ends_with(".md")
            || file.contains(['/', '\\', ':'])
            || body.trim().is_empty()
            || file.len() > 160
            || g.exclude
                .lines()
                .any(|e| e.trim().eq_ignore_ascii_case(file))
        {
            return Err("Укажите имя нового .txt или .md без пути и непустой текст".into());
        }
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(root.join(file))
            .map_err(err)?;
        f.write_all(body.as_bytes()).map_err(err)?;
        return Ok(format!("Создан файл {file}"));
    }
    let listing = name == "list_directory";
    let absolute = listing && g.tools.mode == ApprovalMode::Full && Path::new(arg).is_absolute();
    let root = safe_path(g, if absolute { arg } else { "." })?;
    let mut dirs = vec![if listing {
        safe_path(g, arg)?
    } else {
        root.clone()
    }];
    let needle = arg.to_lowercase();
    let mut found = vec![];
    let mut scanned = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            scanned += 1;
            if scanned > 500 || found.len() >= 60 {
                return Ok(json!({"matches":found,"truncated":true}).to_string());
            }
            let Ok(m) = entry.metadata() else { continue };
            if m.file_attributes() & 0x400 != 0 {
                continue;
            }
            let path = entry.path();
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let rel = if absolute {
                Path::new(arg).join(rel).to_string_lossy().into_owned()
            } else {
                rel.to_string_lossy().replace('\\', "/")
            };
            if safe_path(g, &rel).is_err() {
                continue;
            }
            if listing {
                found.push(json!({"path":rel,"directory":m.is_dir()}))
            } else if m.is_dir() {
                dirs.push(path)
            } else if m.len() <= 262144 {
                if let Ok(body) = read_file(g, &rel) {
                    if let Some((line, s)) = body
                        .lines()
                        .enumerate()
                        .find(|(_, s)| s.to_lowercase().contains(&needle))
                    {
                        found.push(json!({"path":rel,"line":line+1,"text":s.chars().take(200).collect::<String>()}))
                    }
                }
            }
        }
    }
    Ok(json!({"matches":found,"truncated":false}).to_string())
}

fn rub_rate(data: &Value, code: &str) -> Option<f64> {
    if code == "RUB" {
        return Some(1.);
    }
    let v = &data["Valute"][code];
    let value = v["Value"].as_f64()? / v["Nominal"].as_f64()?;
    (value.is_finite() && value > 0.).then_some(value)
}
fn central_bank(base: &str, quote: &str, sources: &mut Vec<(String, String)>) -> Option<String> {
    let url = "https://www.cbr-xml-daily.ru/daily_json.js";
    let data = feeds::json(url)?;
    let rate = rub_rate(&data, base)? / rub_rate(&data, quote)?;
    let day = data["Date"].as_str()?.get(..10)?;
    sources.push(("Курсы ЦБ РФ · CBR XML Daily".into(), url.into()));
    let number = format!("{rate:.8}");
    let number = number
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",");
    Some(format!(
        "1 {base} = {number} {quote} · курс ЦБ РФ на {day} (CBR XML Daily)"
    ))
}
#[test]
fn respects_currency_nominal() {
    let data = json!({"Valute":{"JPY":{"Value":51.5,"Nominal":100}}});
    assert_eq!(rub_rate(&data, "JPY"), Some(0.515));
    assert_eq!(rub_rate(&data, "RUB"), Some(1.));
}
pub fn execute(
    name: &str,
    arg: &str,
    mut g: General,
    sources: &mut Vec<(String, String)>,
) -> Result<String> {
    match name {
        "calculate" => {
            if arg.len() > 256 || !arg.bytes().all(|c| b"0123456789.+-*/^% ()".contains(&c)) {
                return Err("Используйте числа и арифметические знаки".into());
            }
            let v = fasteval::ez_eval(arg, &mut fasteval::EmptyNamespace).map_err(err)?;
            if !v.is_finite() {
                return Err("Результат не определён".into());
            }
            Ok(v.to_string())
        }
        "clock" => Ok(if arg == "local" {
            Local::now().to_rfc3339()
        } else {
            Local::now()
                .with_timezone(
                    &arg.parse::<chrono_tz::Tz>()
                        .map_err(|_| "Неизвестная зона IANA")?,
                )
                .to_rfc3339()
        }),
        "weather" => {
            let data = feeds::tool_weather(arg)?;
            sources.push(("Open-Meteo".into(), "https://open-meteo.com/".into()));
            Ok(data.to_string())
        }
        "rates" => {
            let pair = arg.to_ascii_uppercase().replace(' ', "").replace('-', "/");
            let (base, quote) = pair.split_once('/').ok_or("Пример пары USD/RUB")?;
            let rub = base == "RUB" || quote == "RUB";
            if rub {
                if let Some(rate) = central_bank(base, quote, sources) {
                    return Ok(rate);
                }
            }
            let Some(rates) = feeds::rates() else {
                if !rub {
                    if let Some(rate) = central_bank(base, quote, sources) {
                        return Ok(rate);
                    }
                }
                return Err("Сервисы курсов недоступны".into());
            };
            let rates: Value = serde_json::from_str(&rates).map_err(err)?;
            let rate = |code: &str| {
                rates[code]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|v| *v > 0.)
                    .ok_or("Валюта не найдена")
            };
            let price = rate(quote)? / rate(base)?;
            sources.push((
                "Coinbase".into(),
                "https://api.coinbase.com/v2/exchange-rates?currency=USD".into(),
            ));
            Ok(format!("1 {base} = {price} {quote} · Coinbase"))
        }
        "list_directory" | "grep_files" | "write_file" => files(name, arg, &g),
        "find_files" => {
            g.search.clear();
            // The model only needs paths relative to its permitted folder.
            let paths = mate_storage::search(&g, arg, false)?;
            let matches: Vec<_> = paths
                .iter()
                .filter_map(|path| Path::new(path).strip_prefix(g.folder.trim()).ok())
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .collect();
            Ok(json!(matches).to_string())
        }
        "read_file" => read_file(&g, arg),
        #[cfg(feature = "windows")]
        "media" => mate_windows::media(&format!("assistant:{arg}")).map(|v| v.to_string()),
        _ => Err("Инструмент не найден".into()),
    }
}

#[test]
fn files_stay_in_allowed_folder() {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let folder = root.join("allowed");
    fs::create_dir_all(folder.join("hidden")).unwrap();
    let g = General {
        folder: folder.display().to_string(),
        exclude: "hidden".into(),
        ..Default::default()
    };
    for name in ["hidden/secret.txt", "ok.txt", "../outside.txt"] {
        fs::write(folder.join(name), "Текст").unwrap();
    }
    assert_eq!(read_file(&g, "ok.txt").unwrap(), "Текст");
    assert_eq!(
        read_file(&g, &folder.join("ok.txt").display().to_string()).unwrap(),
        "Текст"
    );
    for name in ["hidden/secret.txt", "../outside.txt", "ok.txt:other"] {
        assert!(read_file(&g, name).is_err());
    }
    assert!(files("write_file", "ok.txt|замена", &g).is_err());
    assert!(files("write_file", "../outside.txt|замена", &g).is_err());
    assert!(files("write_file", "new.md|Новая запись", &g).is_ok());
    assert!(!files("list_directory", ".", &g).unwrap().contains("hidden"));
    let matches = files("grep_files", "текст", &g).unwrap();
    assert!(matches.contains("ok.txt") && !matches.contains("secret"));
    let outside = root.join("outside.txt");
    let outside = outside.to_str().unwrap();
    assert!(read_file(&g, outside).is_err());
    let mut full = g.clone();
    full.tools.mode = ApprovalMode::Full;
    assert_eq!(read_file(&full, outside).unwrap(), "Текст");
    assert!(read_file(&full, folder.join("hidden/secret.txt").to_str().unwrap()).is_err());
    assert!(safe_path(&full, r"\\server\share").is_err());
    assert!(safe_path(&full, r"\\.\pipe\demo").is_err());
    assert!(safe_path(&full, &format!("{outside}:stream")).is_err());
    full.folder.clear();
    let create = format!("{}|Тест", root.join("fresh.md").display());
    assert!(files("write_file", &create, &full).is_ok());
    assert!(files("write_file", &create, &full).is_err());
    assert!(files("list_directory", root.to_str().unwrap(), &full)
        .unwrap()
        .contains("fresh.md"));
    fs::remove_dir_all(root).unwrap();
}
