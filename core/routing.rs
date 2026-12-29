//! Rank local tools without giving the model access to anything outside the
//! advertised permissions. Discovery expands schemas only for this turn.
use serde_json::{json, Value};

const TOPICS: &[(&str, &str)] = &[
    (
        "найд|ищ|поиск|гугл|интернет|ссыл|сайт|ютуб|youtube|новост|веб|поищи|search|покидай",
        "search_web read_page",
    ),
    ("https://|страниц|прочти сай|url", "read_page open_url"),
    (
        "погод|температур|прогноз|осадк|дожд|weather",
        "weather clock",
    ),
    ("врем|час|дата|день|число|сегодня|clock", "clock"),
    (
        "курс|доллар|битко|валют|рубл|евро|рубл|крипт|usd|eur|btc|rub",
        "rates calculate",
    ),
    (
        "счит|вычис|реши|сколько|процент|кальк|*|+|^|равно",
        "calculate",
    ),
    (
        "напом|таймер|будиль|секунд|минут|часа",
        "timer remind list_items clock",
    ),
    (
        "запис|задач|замет|календар|событ|распис|список дел|встреч",
        "list_items add_note add_task add_event clock",
    ),
    (
        "удали|отмени|убери|измени|поменяй|исправ|отмет|готово|заверш",
        "list_items edit_item delete_item",
    ),
    (
        "музык|песн|трек|плейлист|включи|вруби|послуш|вокалоид|исполнител|играет|сыграй",
        "play_music music_library media",
    ),
    (
        "пауз|продолж|дальше|следующ|предыдущ|стоп|останов|плеер|переключ",
        "media",
    ),
    ("громк|тише|звук|тихо", "volume"),
    ("памят|помниш|вспом|знаешь обо мне|recall", "recall"),
    (
        "файл|папк|документ|директор|.txt|.md|.rs|.py|код",
        "list_directory find_files read_file grep_files write_file",
    ),
    (
        "экран|скрин|нажми|клик|мыш|клавиш|напечат",
        "screen computer",
    ),
    (
        "откр|запуст|приложен|программ|paint|блокнот",
        "launch list_apps launch_app open_url",
    ),
    ("окно|окна|переключ", "list_windows focus_window"),
    ("процессор|нагрузк|систем|озу|оперативн", "system_stats"),
    ("эмоци|улыб|радост|груст|злос|удив|smile", "emotion"),
    (
        "анимац|танец|танц|помаш|махни|потяни|движен|клип|прыг|animation",
        "animation",
    ),
    ("mcp|мсп|расширен", "mcp"),
];
pub fn relevant(text: &str, turns: &[(String, String)], key: &str) -> bool {
    let mut query = text
        .rsplit_once("Текущая реплика:\n")
        .map_or(text, |(_, v)| v)
        .to_lowercase();
    let direct = |s: &str| {
        TOPICS.iter().any(|(words, names)| {
            names.split_whitespace().any(|k| k == key) && words.split('|').any(|w| s.contains(w))
        })
    };
    if direct(&query) || query.contains(key) {
        return true;
    }
    if query.chars().count() < 48 {
        if let Some((q, a)) = turns.last() {
            query.push_str(&format!(" {q} {a}").to_lowercase());
        }
    }
    direct(&query)
}
pub fn schemas(all: &[Value], query: &str, turns: &[(String, String)]) -> Vec<Value> {
    let mut chosen = vec![];
    let mut other = vec![];
    for f in all {
        let name = f["name"].as_str().unwrap_or("");
        if relevant(query, turns, name) || matches!(name, "search_web" | "clock" | "calculate") {
            chosen.push(f.clone());
        } else {
            other.push(name)
        }
    }
    if !other.is_empty() {
        chosen.push(json!({"name":"tool_search","description":format!("Подключи нужные функции перед вызовом. Доступны {}",other.join(", ")),"parameters":{"type":"object","properties":{"names":{"type":"string","description":"Имена через пробел"}},"required":["names"],"additionalProperties":false}}));
    }
    chosen
}
#[test]
fn routes_followups() {
    assert!(relevant(
        "Симферополь",
        &[("Погода завтра?".into(), "Где?".into())],
        "weather"
    ));
    assert!(relevant("Включи песню", &[], "play_music"));
    assert_eq!(expected("Включи мне музыку",&[]),Some("play_music"));
    assert_eq!(expected("поищи в памяти",&[]),Some("recall"));
    assert_eq!(expected("поищи файл с паролем",&[]),None);
    assert!(!relevant("привет", &[], "play_music"));
    let v = schemas(
        &[json!({"name":"media"}), json!({"name":"search_web"})],
        "найди ссылку",
        &[],
    );
    assert_eq!(v[0]["name"], "search_web");
    assert_eq!(v[1]["name"], "tool_search");
}

pub fn expected(text: &str, turns: &[(String, String)]) -> Option<&'static str> {
    let s = text
        .rsplit_once("Текущая реплика:\n")
        .map_or(text, |(_, v)| v)
        .to_lowercase();
    let any = |words: &str| words.split('|').any(|w| s.contains(w));
    if s.split_whitespace().any(|w| matches!(w, "не" | "как")) || s.contains("https://") {
        return None;
    }
    if any("памят|файл|папк|документ|задач|заметк|личн|адрес|почт|парол|токен|телефон|ключ доступа|контакт|библиотек|коллекци"){
        return if any("памят")&&any("глянь|поищи|посмотри|проверь|загляни"){Some("recall")}else{None}
    }
    if any("прогноз погод|какая погода")
        || s.chars().count() < 48
            && turns.last().is_some_and(|(q, a)| {
                q.to_lowercase().contains("погод")
                    && a.to_lowercase().contains("город")
                    && a.contains('?')
            })
    {
        return Some("weather");
    }
    if any("поищи|загугл|найди в интернет|найди сайт|веб-поиск")
        || any("ссыл") && any("пришли|покидай|найд|скинь|дай|кидай")
    {
        return Some("search_web");
    }
    if any("включи|вруби|послушаем|запусти")
        && any("песн|трек|музык|вокалоид")
        && !any("пауз|продолж|следующ|предыдущ")
    {
        return Some("play_music");
    }
    if any("доллар к рублю|курс доллара|курс евро|курс рубля")
    {
        return Some("rates");
    }
    if matches!(
        s.trim_end_matches(['!', '.', ')']),
        "давай" | "гоу" | "да" | "что угодно" | "любую"
    ) {
        let (_, last) = turns.last()?;
        let a = last.to_lowercase();
        if a.contains("поищу")
            || a.contains("поискать")
            || a.contains("пришлю")
            || a.contains("могу найти")
        {
            return Some("search_web");
        }
        if a.contains("включить") || a.contains("послушать") {
            return Some("play_music");
        }
    }
    None
}
