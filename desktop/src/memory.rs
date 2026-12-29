//! The graph lives in the desktop process. IPC and files use UUIDs, never petgraph indices.
use super::{connections, err, Result};
use petgraph::{graph::NodeIndex, Graph};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;
pub mod extraction;
mod relations;
mod search;

const MAGIC: &[u8] = b"AIMATE\0\x01";
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: Uuid,
    name: String,
    kind: String,
    note: String,
    aliases: String,
    importance: u8,
    pinned: bool,
    muted: bool,
    position: Option<[f32; 2]>,
    #[serde(default)]
    confirmed: i64,
    #[serde(default)]
    topics: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(default)]
    automatic: bool,
    #[serde(default)]
    ended: i64,
    id: Uuid,
    from: Uuid,
    to: Uuid,
    label: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    #[serde(default = "yes")]
    semantic: bool,
    #[serde(default = "default_days")]
    forget_days: u16,
    #[serde(default)]
    auto: extraction::Options,
    enabled: bool,
    capture: bool,
    depth: u8,
    limit: u8,
    minimum: u8,
}
fn yes() -> bool {
    true
}
fn default_days() -> u16 {
    90
}
impl Node {
    fn expired(&self, s: &Settings, now: i64) -> bool {
        self.confirmed > 0
            && !self.pinned
            && self.importance < 70
            && s.forget_days > 0
            && now.saturating_sub(self.confirmed) >= i64::from(s.forget_days) * 86400
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auto: Default::default(),
            semantic: true,
            forget_days: default_days(),
            enabled: false,
            capture: false,
            depth: 1,
            limit: 8,
            minimum: 0,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    #[serde(default)]
    pending: Vec<extraction::Proposal>,
    settings: Settings,
    nodes: Vec<Node>,
    links: Vec<Link>,
}

struct Memory {
    // User edits invalidate in-flight jobs. Consecutive background additions may coexist.
    generation: Uuid,
    status: String,
    data: Snapshot,
    graph: Graph<usize, usize>,
    search: std::sync::OnceLock<search::Search>,
    revision: Uuid,
    recovered: bool,
}
fn valid(s: &str, limit: usize) -> bool {
    !s.trim().is_empty() && s.chars().count() <= limit && !s.contains('\0')
}
impl Memory {
    fn build(data: Snapshot) -> Result<Self> {
        let s = &data.settings;
        extraction::validate(&data)?;
        if s.forget_days > 3650 || s.depth > 3 || !(1..=30).contains(&s.limit) || s.minimum > 100 {
            return Err("Проверьте настройки памяти".into());
        }
        if data.nodes.len() > 5000 || data.links.len() > 15000 {
            return Err("Предел графа — 5000 узлов и 15 000 связей".into());
        }
        let mut graph = Graph::new();
        let mut ids = HashMap::new();
        for (i, n) in data.nodes.iter().enumerate() {
            if n.id.is_nil()
                || ids.insert(n.id, graph.add_node(i)).is_some()
                || !valid(&n.name, 120)
                || !matches!(
                    n.kind.as_str(),
                    "person" | "fact" | "event" | "project" | "place" | "interest" | "other"
                )
                || n.topics.chars().count() > 250
                || n.confirmed < 0
                || n.note.chars().count() > 3000
                || n.aliases.chars().count() > 300
                || n.importance > 100
                || n.position
                    .is_some_and(|p| p.iter().any(|v| !v.is_finite() || v.abs() > 100000.))
            {
                return Err("Некорректный узел или повтор идентификатора".into());
            }
        }
        let mut link_ids = HashSet::new();
        let mut pairs = HashSet::new();
        for (i, e) in data.links.iter().enumerate() {
            let (Some(&a), Some(&b)) = (ids.get(&e.from), ids.get(&e.to)) else {
                return Err("Связь указывает на отсутствующий узел".into());
            };
            if e.ended < 0
                || a == b
                || e.id.is_nil()
                || ids.contains_key(&e.id)
                || !link_ids.insert(e.id)
                || !valid(&e.label, 80)
                || (e.ended == 0 && !pairs.insert((a, b, e.label.trim().to_lowercase())))
            {
                return Err("Проверьте название, направление и дубликаты связей".into());
            }
            if e.ended == 0 {
                graph.add_edge(a, b, i);
            }
        }
        Ok(Self {
            generation: Uuid::new_v4(),
            status: String::new(),
            data,
            graph,
            search: Default::default(),
            revision: Uuid::new_v4(),
            recovered: false,
        })
    }

    fn context(&self, query: &str) -> String {
        if !self.data.settings.enabled || self.recovered {
            return String::new();
        }
        self.recall(query)
    }

    fn recall(&self, query: &str) -> String {
        let s = &self.data.settings;
        let node = |i: NodeIndex| &self.data.nodes[self.graph[i]];
        let ordered = self
            .search
            .get_or_init(|| search::Search::build(&self.data))
            .ranked(self, query);
        let mut selected = HashSet::new();
        let mut lines = Vec::new();
        let mut budget = 6000;
        for i in ordered.into_iter().take(s.limit as usize) {
            let n = node(i);
            let line = serde_json::json!([
                n.name,
                n.aliases,
                n.note.chars().take(700).collect::<String>(),
                match n.kind.as_str() {
                    "interest" => "интерес",
                    "fact" => "факт",
                    "event" => "событие",
                    "project" => "проект",
                    "place" => "место",
                    "person" => "человек",
                    _ => "другое",
                }
            ])
            .to_string();
            let size = line.chars().count() + 1;
            if size > budget {
                break;
            }
            budget -= size;
            lines.push(line);
            selected.insert(n.id);
        }
        if lines.is_empty() {
            return String::new();
        }
        for edge in self.graph.edge_indices() {
            let (a, b) = self.graph.edge_endpoints(edge).unwrap();
            let (a, b) = (node(a), node(b));
            if selected.contains(&a.id) && selected.contains(&b.id) {
                let line = format!(
                    "Связь {}",
                    serde_json::json!([a.name, self.data.links[self.graph[edge]].label, b.name])
                );
                let size = line.chars().count() + 1;
                if size > budget {
                    break;
                }
                budget -= size;
                lines.push(line);
            }
        }
        lines.join("\n")
    }
}

fn encode(data: &Snapshot) -> Result<Vec<u8>> {
    let mut bytes = MAGIC.to_vec();
    let payload = rmp_serde::to_vec_named(data).map_err(err)?;
    if payload.len() + 12 > MAX_BYTES {
        return Err("Память превышает 8 МБ".into());
    }
    bytes.extend(crc32fast::hash(&payload).to_le_bytes());
    bytes.extend(payload);
    Ok(bytes)
}
fn decode(bytes: &[u8]) -> Result<Memory> {
    if bytes.len() > MAX_BYTES || bytes.len() < 12 || !bytes.starts_with(MAGIC) {
        return Err("Неподдерживаемый формат или версия файла .amemory".into());
    }
    let payload = &bytes[12..];
    if crc32fast::hash(payload).to_le_bytes() != bytes[8..12] {
        return Err("Нарушена целостность файла памяти".into());
    }
    let mut cursor = std::io::Cursor::new(payload);
    let data = Snapshot::deserialize(&mut rmp_serde::Deserializer::new(&mut cursor))
        .map_err(|_| "Ошибка чтения данных графа")?;
    if cursor.position() != payload.len() as u64 {
        return Err("Лишние данные в файле памяти".into());
    }
    Memory::build(data)
}
fn read(path: &Path) -> Result<Memory> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(err)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    decode(&bytes)
}
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut f = File::create_new(&tmp).map_err(err)?;
    let result = (|| {
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map_err(err)
}
fn path() -> Result<PathBuf> {
    Ok(connections::path()
        .ok_or("Нет папки данных")?
        .with_file_name("memory.amemory"))
}
fn backup(path: &Path) -> PathBuf {
    path.with_extension("amemory.bak")
}
fn load(path: &Path) -> Result<Memory> {
    let bak = backup(path);
    if !path.try_exists().map_err(err)? && !bak.try_exists().map_err(err)? {
        return Memory::build(Snapshot::default());
    }
    read(path).or_else(|e| {
        let mut m = read(&bak).map_err(|_| {
            format!("Не удалось открыть память ({e}) и резервную копию. Сохраните оба файла перед восстановлением.")
        })?;
        m.recovered = true;
        m.data.settings.enabled = false;
        m.data.settings.capture = false;
        m.data.settings.auto.mode = extraction::Mode::Off;
        Ok(m)
    })
}
impl Memory {
    fn commit(&mut self, path: &Path, revision: Uuid, data: Snapshot) -> Result<()> {
        if self.revision != revision {
            return Err("Память изменилась. Обновите данные перед сохранением.".into());
        }
        let next = Self::build(data)?;
        let bytes = encode(&next.data)?;
        fs::create_dir_all(path.parent().unwrap()).map_err(err)?;
        if !self.recovered {
            write(&backup(path), &encode(&self.data)?)?;
        }
        write(path, &bytes)?;
        *self = next;
        Ok(())
    }
    fn view(&self) -> serde_json::Value {
        serde_json::json!({"data":self.data,"revision":self.revision,"recovered":self.recovered,"status":self.status,"vectors":search::available()})
    }
}
static STORE: Mutex<Option<Memory>> = Mutex::new(None);
fn access<T>(op: impl FnOnce(&mut Memory, &Path) -> Result<T>) -> Result<T> {
    let path = path()?;
    let mut store = STORE.lock().map_err(err)?;
    if store.is_none() {
        *store = Some(load(&path)?)
    }
    op(store.as_mut().unwrap(), &path)
}

fn command_body(text: &str) -> Option<&str> {
    static COMMAND: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let command = COMMAND.get_or_init(|| {
        regex::Regex::new(
            r"(?i)^(?:пожалуйста[,\s]+)?(?:запомни|remember)(?:\s*:\s*|(?:\s*[,—–-]\s*|\s+)(?:пожалуйста[,\s]+)?(?:(?:что|that)\s+)?)",
        ).unwrap()
    });
    let text = text.trim();
    let prefix = command.find(text)?;
    let body = &text[prefix.end()..];
    if !prefix.as_str().contains(':') {
        if body.ends_with('?')
            || matches!(body.to_lowercase().as_str(), "пожалуйста" | "что" | "that")
        {
            return None;
        }
    }
    body.chars().any(char::is_alphanumeric).then_some(body)
}

// Decide what the app can do and tell the model from the same settings snapshot.
// Only run the selected action once the reply and the chat have been saved.
pub enum AfterReply<'a> {
    None,
    Notice(&'static str),
    Capture(Uuid, &'a str),
    Analyze { ticket: Uuid, command: bool },
}

impl AfterReply<'_> {
    pub fn run(self, chat: &crate::Chat, target: crate::Target, history: bool) -> Option<String> {
        match self {
            Self::None => None,
            Self::Notice(message) => Some(message.into()),
            Self::Analyze { ticket, command } => {
                extraction::schedule(chat, target, history, ticket)
                    .err()
                    .or_else(|| {
                        command.then(|| "«Запомни» выключено. Автоанализ работает отдельно.".into())
                    })
            }
            Self::Capture(generation, body) => Some(
                match access(|m, path| {
                    if generation != m.generation {
                        return Err("Граф или настройки изменились. Повторите команду.".into());
                    }
                    m.remember(path, body)
                }) {
                    Ok(true) => "Добавлено в память".into(),
                    Ok(false) => "Такая запись уже есть в памяти".into(),
                    Err(e) => format!("Память не сохранена. {e}"),
                },
            ),
        }
    }
}

pub fn tool_recall(query:&str)->Result<String>{
    access(|m,_|Ok(m.context(query)))
}
pub fn prepare<'a>(
    instruction: &mut String,
    history: bool,
    text: &'a str,
    fresh: bool,
) -> (String, AfterReply<'a>) {
    access(|m, _| Ok(m.prepare(instruction, history, text, fresh))).unwrap_or_else(|_| {
        instruction.push_str("\nГраф памяти сейчас недоступен. Чтение и запись невозможны.");
        let action = if fresh && command_body(text).is_some() {
            AfterReply::Notice("Не удалось открыть память")
        } else {
            AfterReply::None
        };
        (String::new(), action)
    })
}
impl Memory {
    fn prepare<'a>(
        &self,
        instruction: &mut String,
        history: bool,
        text: &'a str,
        fresh: bool,
    ) -> (String, AfterReply<'a>) {
        use extraction::Mode;
        let s = &self.data.settings;
        instruction.push_str("\nТекущие настройки AI Mate. ");
        instruction.push_str(if self.recovered {
            "Открыта резервная копия графа. Чтение и запись для чата отключены."
        } else if !s.enabled {
            "Чтение графа отключено («Использовать в ответах»)."
        } else if !history {
            "Чтение графа приостановлено, так как выключено «Использовать историю для ответов»."
        } else {
            "Чтение графа включено."
        });
        instruction.push_str(if s.capture {
            " Запись по команде «Запомни …» включена для новых сообщений."
        } else {
            " Запись по команде «Запомни …» выключена. При такой просьбе подскажи, где её включить."
        });
        instruction.push_str(match s.auto.mode {
            Mode::Off => " Автоанализ выключен.",
            Mode::Review => " Автоанализ может предложить факты после ответа. Для записи нужно подтверждение пользователя.",
            Mode::Auto => " Автоанализ после ответа может сам добавить подходящие факты и связи. Сохранение не гарантировано.",
        });
        let context = if history && !text.is_empty() {
            self.context(text)
        } else {
            String::new()
        };
        let command = command_body(text);
        let action = if !fresh {
            if command.is_some() {
                instruction.push_str(" При редактировании или повторной отправке запись и автоанализ не запускаются.");
            }
            AfterReply::None
        } else if let Some(body) = command.filter(|_| s.capture && !self.recovered) {
            if body.chars().count() > 3000 {
                instruction
                    .push_str(" Команда превышает лимит в 3000 символов и не будет сохранена.");
                AfterReply::Notice("Запись длиннее 3000 символов")
            } else {
                instruction.push_str(" Приложение распознало команду в текущем сообщении. После успешного ответа оно сохранит текст команды как факт без вложений и автоанализа. Кратко подтверди, что запрос принят. Итог записи покажет приложение.");
                AfterReply::Capture(self.generation, body)
            }
        } else if s.auto.mode != Mode::Off && !self.recovered {
            if command.is_some() {
                instruction.push_str(" Сейчас пользователь просит запомнить факт. Объясни разницу между выключенной записью по команде и включённым автоанализом.");
            }
            AfterReply::Analyze {
                ticket: self.generation,
                command: command.is_some(),
            }
        } else if command.is_some() {
            AfterReply::Notice("Запись по команде выключена в настройках памяти")
        } else {
            AfterReply::None
        };
        (context, action)
    }

    fn remember(&mut self, path: &Path, body: &str) -> Result<bool> {
        if !self.data.settings.capture || self.recovered {
            return Ok(false);
        }
        if body.chars().count() > 3000 {
            return Err("Запись длиннее 3000 символов".into());
        }
        let name = body.chars().take(80).collect::<String>();
        let note = if name == body {
            String::new()
        } else {
            body.to_owned()
        };
        if self
            .data
            .nodes
            .iter()
            .any(|n| n.name == name && n.note == note)
        {
            return Ok(false);
        }
        let mut data = self.data.clone();
        data.nodes.push(Node {
            confirmed: 0,
            topics: String::new(),
            id: Uuid::new_v4(),
            name,
            kind: "fact".into(),
            note,
            aliases: String::new(),
            importance: 50,
            pinned: false,
            muted: false,
            position: None,
        });
        self.commit(path, self.revision, data).map(|_| true)
    }
}

#[tauri::command]
pub async fn memory(
    action: String,
    revision: Option<Uuid>,
    data: Option<serde_json::Value>,
) -> Result<serde_json::Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = || rfd::FileDialog::new().add_filter("AI Mate · Память", &["amemory"]);
        match action.as_str() {
            "read" => access(|m, _| Ok(m.view())),
            "tidy" => access(|m, _| Ok(serde_json::json!(relations::tidy(m.data.clone())))),
            "status" => {
                access(|m, _| Ok(serde_json::json!({"revision":m.revision,"status":m.status})))
            }
            "review" => access(|m, path| {
                extraction::review(m, path, revision, data.ok_or("Нет выбранных записей")?)?;
                Ok(m.view())
            }),
            "preview" => access(|m, _| {
                let query = data
                    .as_ref()
                    .and_then(|v| v.as_str())
                    .ok_or("Введите запрос")?;
                Ok(serde_json::json!(m.recall(query)))
            }),
            "save" => access(|m, path| {
                let data = serde_json::from_value(data.ok_or("Нет данных")?).map_err(err)?;
                m.commit(path, revision.ok_or("Нет версии")?, data)?;
                Ok(m.view())
            }),
            "backup" => access(|_, path| Ok(serde_json::json!(read(&backup(path))?.data))),
            "import" => {
                let Some(file) = dialog().pick_file() else {
                    return Ok(serde_json::Value::Null);
                };
                Ok(serde_json::json!(read(&file)?.data))
            }
            "export" => {
                let bytes = access(|m, _| {
                    if Some(m.revision) != revision {
                        return Err("Сначала обновите память".into());
                    }
                    let mut export = m.data.clone();
                    export.pending.clear();
                    encode(&export)
                })?;
                let Some(file) = dialog().set_file_name("AI Mate.amemory").save_file() else {
                    return Ok(serde_json::Value::Null);
                };
                if !file
                    .extension()
                    .is_some_and(|v| v.eq_ignore_ascii_case("amemory"))
                {
                    return Err("Используйте расширение .amemory".into());
                }
                let current = path()?;
                if file.exists() && fs::canonicalize(&file).ok() == fs::canonicalize(current).ok() {
                    return Err("Выберите отдельный файл для экспорта".into());
                }
                write(&file, &bytes)?;
                Ok(serde_json::json!(true))
            }
            _ => Err("Неизвестная операция".into()),
        }
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Snapshot {
        let nodes: Vec<_> = ["Андрей", "Саша", "Рекс"]
            .into_iter()
            .map(|name| Node {
                confirmed: 0,
                topics: String::new(),
                id: Uuid::new_v4(),
                name: name.into(),
                kind: "person".into(),
                note: String::new(),
                aliases: String::new(),
                importance: 50,
                pinned: false,
                muted: false,
                position: Some([10.5, -47.]),
            })
            .collect();
        let links = nodes
            .windows(2)
            .map(|p| Link {
                automatic: false,
                ended: 0,
                id: Uuid::new_v4(),
                from: p[0].id,
                to: p[1].id,
                label: "знает".into(),
            })
            .collect();
        Snapshot {
            pending: vec![],
            nodes,
            links,
            settings: Settings {
                enabled: true,
                ..Default::default()
            },
        }
    }
    #[test]
    fn natural_commands_require_a_leading_word_and_a_fact() {
        for text in [
            "Запомни: я люблю кофе",
            "Запомни я люблю кофе",
            "Запомни, что я люблю кофе",
            "ЗАПОМНИ, пожалуйста, что я люблю кофе",
            "Пожалуйста, запомни — я люблю кофе",
            "Remember that я люблю кофе",
        ] {
            assert_eq!(command_body(text), Some("я люблю кофе"), "{text}");
        }
        for text in [
            "Запомни",
            "Запомни:   ",
            "Запомни...",
            "Запомнишь мой адрес?",
            "Запомнишь: факт",
            "Не запомни это",
            "Пример команды Запомни: тест",
            "Remember when we met?",
            "Запомни, что я люблю?",
        ] {
            assert_eq!(command_body(text), None, "{text}");
        }
        assert_eq!(
            command_body("Запомни: что такое граф?"),
            Some("что такое граф?")
        );
    }

    #[test]
    fn settings_explain_the_actual_write_path_without_exposing_data() {
        let mut m = Memory::build(sample()).unwrap();
        let command = "Запомни, что Саша любит кофе";
        let mut prompt = String::new();
        let (context, action) = m.prepare(&mut prompt, false, command, true);
        assert!(context.is_empty() && !prompt.contains("Саша"));
        assert!(prompt.contains("историю") && prompt.contains("выключена"));
        assert!(matches!(action, AfterReply::Notice(_)));
        m.data.settings.auto.mode = extraction::Mode::Auto;
        prompt.clear();
        let (context, action) = m.prepare(&mut prompt, true, command, true);
        assert!(context.contains("Саша") && !prompt.contains("Саша"));
        assert!(prompt.contains("Чтение графа включено") && prompt.contains("не гарантировано"));
        assert!(matches!(action, AfterReply::Analyze { command: true, .. }));
        m.data.settings.auto.mode = extraction::Mode::Review;
        m.data.settings.capture = true;
        m.data.settings.enabled = false;
        prompt.clear();
        let (context, action) = m.prepare(&mut prompt, true, command, true);
        assert!(context.is_empty() && prompt.contains("Чтение графа отключено"));
        assert!(
            prompt.contains("подтверждение пользователя") && prompt.contains("распознало команду")
        );
        assert!(matches!(action, AfterReply::Capture(_, "Саша любит кофе")));
        assert!(matches!(
            m.prepare(&mut String::new(), true, command, false).1,
            AfterReply::None
        ));
        assert!(matches!(
            m.prepare(
                &mut String::new(),
                true,
                &format!("Запомни {}", "я".repeat(3001)),
                true
            )
            .1,
            AfterReply::Notice(_)
        ));
    }

    #[test]
    fn command_facts_survive_reopening_and_answer_personal_questions() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let file = dir.join("memory.amemory");
        let mut m = load(&file).unwrap();
        m.data.settings.capture = true;
        m.data.settings.enabled = true;
        m.data.settings.semantic = false;
        for text in [
            "Запомни, что меня зовут Вера",
            "Запомни я люблю кофе",
            "Запомни: моего кота зовут Барсик",
        ] {
            let mut instruction = String::new();
            let (_, action) = m.prepare(&mut instruction, true, text, true);
            let AfterReply::Capture(_, body) = action else {
                panic!("{instruction}")
            };
            assert!(m.remember(&file, body).unwrap());
        }
        let m = load(&file).unwrap();
        for q in ["Как меня зовут?", "Какое моё имя?"] {
            let facts = m.context(q);
            assert!(
                facts.contains("Вера") && !facts.contains("кофе") && !facts.contains("Барсик"),
                "{facts}"
            );
        }
        assert!(m.context("Что мне нравится?").contains("кофе"));
        assert!(m.context("Что в графе памяти?").contains("Вера"));
        assert!(m.context("Как устроен граф памяти?").is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn explicit_capture_is_opt_in_and_deduplicated() {
        assert_eq!(command_body("Запомни:   "), None);
        assert_eq!(command_body("Пример команды Запомни: тест"), None);
        let body = command_body(" ЗАПОМНИ: Саша любит кофе ").unwrap();
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let file = dir.join("memory.amemory");
        let mut m = load(&file).unwrap();
        assert!(!m.remember(&file, body).unwrap());
        assert!(!file.exists());
        m.data.settings.capture = true;
        assert!(m.remember(&file, body).unwrap());
        assert!(!m.remember(&file, body).unwrap());
        let m = load(&file).unwrap();
        assert_eq!(m.data.nodes.len(), 1);
        assert!(m.context("кофе").is_empty());
        assert!(m.recall("кофе").contains("Саша"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn portable_snapshot_and_validation() {
        let data = sample();
        let mut bytes = encode(&data).unwrap();
        let loaded = decode(&bytes).unwrap();
        assert_eq!(serde_json::json!(data), loaded.view()["data"]);
        bytes[15] ^= 1;
        assert!(decode(&bytes).is_err());
        assert!(decode(&bytes[..5]).is_err());
        let mut dangling = data.clone();
        dangling.nodes.pop();
        assert!(decode(&encode(&dangling).unwrap()).is_err());
        let mut dup = data.clone();
        dup.nodes.push(data.nodes[0].clone());
        assert!(Memory::build(dup).is_err());
        let mut dup = data.clone();
        dup.links.push(Link {
            id: Uuid::new_v4(),
            ..data.links[0].clone()
        });
        assert!(Memory::build(dup).is_err());
        let mut bad = data;
        bad.settings.depth = 4;
        assert!(Memory::build(bad).is_err());
    }
    #[test]
    fn recall_respects_privacy_depth_and_limits() {
        let mut data = sample();
        data.nodes[0].aliases = "Andrew".into();
        let get = |d: &Snapshot| {
            Memory::build(d.clone())
                .unwrap()
                .context("Кто такой ANDREW?")
        };
        assert!(get(&data).contains("Саша"));
        assert!(!get(&data).contains("Рекс"));
        data.settings.depth = 2;
        assert!(get(&data).contains("Рекс"));
        data.nodes[1].muted = true;
        assert!(!get(&data).contains("Рекс"));
        data.nodes[2].pinned = true;
        data.settings.limit = 1;
        assert!(get(&data).contains("Рекс"));
        assert!(!get(&data).contains("Андрей"));
        data.nodes[2].muted = true;
        data.settings.minimum = 51;
        assert!(get(&data).is_empty());
        data.nodes[0].pinned = true;
        data.settings.enabled = false;
        assert!(get(&data).is_empty());
    }
    #[test]
    fn stale_writes_and_corruption_do_not_destroy_good_snapshot() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let file = dir.join("memory.amemory");
        let mut m = load(&file).unwrap();
        let first = m.revision;
        m.commit(&file, first, sample()).unwrap();
        assert!(m.commit(&file, first, Snapshot::default()).is_err());
        assert_eq!(load(&file).unwrap().data.nodes.len(), 3);
        m.commit(&file, m.revision, Snapshot::default()).unwrap();
        fs::write(&file, b"broken").unwrap();
        let mut recovered = load(&file).unwrap();
        assert!(recovered.recovered);
        assert!(recovered.context("Саша").is_empty());
        assert_eq!(recovered.data.nodes.len(), 3);
        recovered
            .commit(&file, recovered.revision, recovered.data.clone())
            .unwrap();
        assert_eq!(read(&file).unwrap().data.nodes.len(), 3);
        assert_eq!(read(&backup(&file)).unwrap().data.nodes.len(), 3);
        fs::remove_dir_all(dir).unwrap();
    }
}
