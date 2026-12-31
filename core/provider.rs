use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub fallback: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub temperature: Option<u8>,
    #[serde(default)]
    pub top_p: Option<u8>,
    pub name: String,
    pub url: String,
    pub model: String,
    pub codex: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Target {
    pub profile: Profile,
    pub key: String,
}

fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn execute(
    mut cmd: Command,
    input: String,
    timeout: u64,
    mut on_line: impl FnMut(&str),
) -> Result<String, String> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Не удалось запустить клиент провайдера. Проверьте PATH.")?;
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let (tx, rx) = mpsc::sync_channel(32);
    let reader = std::thread::spawn(move || -> std::io::Result<()> {
        for line in BufReader::new(stdout.take(8 * 1024 * 1024)).lines() {
            if tx.send(line?).is_err() {
                break;
            }
        }
        Ok(())
    });
    let started = Instant::now();
    let limit = Duration::from_secs(timeout);
    let mut result = String::new();
    while let Ok(line) = rx.recv_timeout(limit.saturating_sub(started.elapsed())) {
        on_line(&line);
        result.push_str(&line);
        result.push('\n');
    }
    result.pop();
    loop {
        if let Some(status) = child.try_wait().map_err(|_| "Ошибка процесса")? {
            if !status.success() {
                return Err(
                    "Провайдер недоступен. Проверьте адрес, вход и выбранную модель.".into(),
                );
            }
            break;
        }
        if started.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Превышено время ожидания ответа.".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    writer
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or("Ошибка отправки")?;
    reader
        .join()
        .ok()
        .and_then(Result::ok)
        .ok_or("Ошибка чтения ответа")?;
    Ok(result)
}

pub fn codex() -> Command {
    #[cfg(windows)]
    {
        static EXE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        return command(EXE.get_or_init(|| {
            if let Some(paths) = std::env::var_os("PATH") {
                if let Some(path) = std::env::split_paths(&paths)
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join("codex.exe"))
                    .find(|p| p.is_file())
                {
                    return path.to_string_lossy().into_owned();
                }
            }
            let package = command("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "(Get-AppxPackage -Name OpenAI.Codex).InstallLocation",
                ])
                .output();
            if let Ok(out) = package {
                let root = String::from_utf8_lossy(&out.stdout);
                let path = std::path::Path::new(root.trim()).join(r"app\resources\codex.exe");
                if path.is_absolute() && path.is_file() {
                    return path.to_string_lossy().into_owned();
                }
            }
            "codex".into()
        }));
    }
    #[cfg(not(windows))]
    command("codex")
}

pub fn codex_endpoint(url: &str) -> Result<&str, String> {
    match url {
        "" | crate::connections::SSH_URL => Ok(url),
        _ => Err("Неизвестный адрес Codex".into()),
    }
}

pub(crate) fn remote_codex(action: &str) -> Command {
    let mut cmd = command("ssh");
    cmd.args([
        "-T",
        "-oBatchMode=yes",
        "-oStrictHostKeyChecking=yes",
        "-oConnectTimeout=10",
        "-oServerAliveInterval=20",
        "-oServerAliveCountMax=3",
        "-oClearAllForwardings=yes",
        "-a",
        "-x",
        "ai-mate-vps",
        "ai-mate-server",
        action,
    ]);
    cmd
}

pub(crate) fn check_codex(url: &str) -> Result<(), String> {
    if codex_endpoint(url)?.is_empty() {
        return check_login();
    }
    let status = execute(remote_codex("status"), String::new(), 20, |_| {}).map_err(|_| {
        "Проверьте OpenSSH, ключ, известный хост и команду ssh ai-mate-vps ai-mate-server status"
    })?;
    if status
        .lines()
        .any(|line| line.trim() == "Logged in using ChatGPT")
    {
        Ok(())
    } else {
        Err("Проверьте вход через ChatGPT на VPS.".into())
    }
}

pub fn check_login() -> Result<(), String> {
    let out = codex()
        .args(["login", "status"])
        .output()
        .map_err(|_| "Установите Codex CLI и выполните codex login.")?;
    if out.status.success()
        && [out.stdout, out.stderr].iter().any(|s| {
            String::from_utf8_lossy(s)
                .lines()
                .any(|line| line.trim() == "Logged in using ChatGPT")
        })
    {
        Ok(())
    } else {
        Err("Выполните codex login и выберите вход через ChatGPT.".into())
    }
}

#[cfg(test)]
fn catalog_models(raw: &str) -> Vec<String> {
    catalog(raw).into_iter().map(|m| m.0).collect()
}
type Model = (String, Vec<String>);
fn catalog(raw: &str) -> Vec<Model> {
    let Ok(data) = serde_json::from_str::<Value>(raw) else {
        return vec![];
    };
    data["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["visibility"] == "list")
        .filter_map(|m| {
            let id = m["slug"].as_str().filter(|s| !s.is_empty())?;
            let levels = m["supported_reasoning_levels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["effort"].as_str().map(str::to_owned))
                .collect();
            Some((id.to_owned(), levels))
        })
        .collect()
}

pub fn endpoint(url: &str) -> Result<&str, String> {
    let url = url.trim().trim_end_matches('/');
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("Укажите URL с https:// или локальный http://")?
        .split('/')
        .next()
        .unwrap_or_default();
    if host.is_empty()
        || url.contains(['@', '?', '#', '\\', '"'])
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Проверьте URL. Ключ укажите в отдельном поле.".into());
    }
    if url.starts_with("http://")
        && !["localhost", "127.0.0.1", "[::1]"].iter().any(|h| {
            host == *h
                || host
                    .strip_prefix(h)
                    .and_then(|v| v.strip_prefix(':'))
                    .is_some_and(|p| p.parse::<u16>().is_ok())
        })
    {
        return Err("Для удалённого сервера нужен HTTPS.".into());
    }
    Ok(url)
}

fn parse_json(raw: &str) -> Result<Value, String> {
    serde_json::from_str(raw).map_err(|_| "Сервер вернул некорректный JSON".into())
}

const CONTEXT_ERROR: &str = "Сообщение не помещается в контекст модели. Откройте новый чат, сократите документ или увеличьте контекст в настройках сервера.";

// Use only known error categories. A server may echo the prompt or the data URL.
fn rejection(data: &str) -> Option<&'static str> {
    let response = parse_json(data).ok()?;
    let reason = response["error"]["message"]
        .as_str()
        .or_else(|| response["error"].as_str())
        .or_else(|| response["message"].as_str())?
        .to_ascii_lowercase();
    if [
        "context length",
        "context window",
        "context size",
        "n_ctx",
        "too many tokens",
        "context overflow",
        "exceeds the available context",
    ]
    .iter()
    .any(|key| reason.contains(key))
    {
        return Some(CONTEXT_ERROR);
    }
    if [
        "does not support image",
        "doesn't support image",
        "not support vision",
        "image input is not supported",
        "multimodal projector",
        "mmproj",
        "text-only",
    ]
    .iter()
    .any(|key| reason.contains(key))
    {
        return Some("Модель не принимает изображения. Выберите модель со зрением и проверьте, что загружен её визуальный модуль.");
    }
    None
}

pub use mate_contracts::TokenUsage;

trait HttpUsage {
    fn update_http(&mut self, usage: &Value);
}
impl HttpUsage for TokenUsage {
    fn update_http(&mut self, usage: &Value) {
        if !usage.is_object() {
            return;
        }
        self.input_tokens = usage["prompt_tokens"].as_u64().or(self.input_tokens);
        self.cached_tokens = usage["prompt_tokens_details"]["cached_tokens"].as_u64().or(self.cached_tokens);
        self.context_tokens = usage["total_tokens"].as_u64().or(self.context_tokens);
        if let Some(total) = usage["completion_tokens"].as_u64() {
            self.total = Some(total);
        }
        if let Some(reasoning) = usage["completion_tokens_details"]["reasoning_tokens"].as_u64() {
            self.reasoning = Some(reasoning);
        }
    }
}

#[test]
fn token_counts_sum_calls_but_keep_only_last_context() {
    let mut turn = TokenUsage::default();
    for (input, output, cached) in [(10740,18,9900), (11138,52,10324)] {
        let mut usage = TokenUsage::default();
        usage.update_http(&json!({"prompt_tokens": input, "completion_tokens":output,
            "prompt_tokens_details":{"cached_tokens":cached}}));
        usage.update_http(&Value::Null);
        turn.add(usage);
    }
    assert_eq!(turn.input_tokens, Some(21878));
    assert_eq!(turn.total, Some(70));
    assert_eq!(turn.context_tokens, Some(11190));
    assert_eq!(turn.cached_tokens, Some(20224));
    assert_eq!(turn.model_requests, Some(2));
    turn.add(TokenUsage::default());
    assert_eq!(turn.total, None);
    assert_eq!(turn.context_tokens, None);
}

pub(crate) enum StreamPart<'a> {
    Generated(String),
    Activity(String),
    Answer(&'a str),
    Reasoning(&'a str),
}

fn reasoning_text(message: &Value) -> Option<&str> {
    ["reasoning_content", "reasoning"]
        .into_iter()
        .find_map(|field| message[field].as_str().filter(|s| !s.is_empty()))
}

// Some local templates emit a closing tag without the opening tag.
pub fn split_thought(text: &str) -> (&str, &str) {
    if let Some((before, after)) = text.rsplit_once("</think>") {
        if !before.contains('`') && !after.trim().is_empty() {
            return (
                before.trim().trim_start_matches("<think>").trim(),
                after.trim(),
            );
        }
    }
    ("", text)
}
#[test]
fn separates_local_model_tags() {
    assert_eq!(split_thought("план\n</think>\nОтвет"), ("план", "Ответ"));
    assert_eq!(
        split_thought("<think>план</think> Ответ"),
        ("план", "Ответ")
    );
    assert_eq!(
        split_thought("Тег `</think>` — пример").1,
        "Тег `</think>` — пример"
    );
}
#[derive(Default)]
struct ChatStream {
    calls: std::collections::BTreeMap<usize, Value>,
    reasoning: String,
    received: bool,
    done: bool,
    finished: bool,
    answer: String,
    usage: TokenUsage,
    error: Option<String>,
}

impl ChatStream {
    fn read(&mut self, line: &str, emit: &mut dyn FnMut(StreamPart<'_>)) {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            return;
        };
        if self.done || self.error.is_some() || data.is_empty() {
            return;
        }
        self.received = true;
        if data == "[DONE]" {
            self.done = true;
            return;
        }
        let chunk = match parse_json(data) {
            Ok(value) if value["error"].is_null() => value,
            Ok(_) => {
                self.error = Some(
                    rejection(data)
                        .unwrap_or("Провайдер прервал генерацию ответа")
                        .into(),
                );
                return;
            }
            Err(message) => {
                self.error = Some(message);
                return;
            }
        };
        self.usage.update_http(&chunk["usage"]);
        let choice = &chunk["choices"][0];
        if let Some(text) = reasoning_text(&choice["delta"]) {
            self.reasoning.push_str(text);
            emit(StreamPart::Reasoning(text));
        }
        if let Some(delta) = choice["delta"]["content"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            self.answer.push_str(delta);
            emit(StreamPart::Answer(delta));
        }
        if let Some(parts) = choice["delta"]["tool_calls"].as_array() {
            for part in parts {
                let i = part["index"].as_u64().unwrap_or(0) as usize;
                if i >= crate::tools::LIMIT {
                    self.error = Some("Слишком много вызовов".into());
                    return;
                }
                let call = self.calls.entry(i).or_insert_with(
                    || json!({"type":"function","id":"","function":{"name":"","arguments":""}}),
                );
                if let Some(id) = part["id"].as_str().filter(|v| !v.is_empty()) {
                    call["id"] = json!(id);
                }
                for key in ["name", "arguments"] {
                    if let Some(s) = part["function"][key].as_str() {
                        let old = call["function"][key].as_str().unwrap_or("");
                        if old.len() + s.len() > 16384 {
                            self.error = Some("Слишком длинные аргументы".into());
                            return;
                        }
                        call["function"][key] = json!(format!("{old}{s}"));
                    }
                }
            }
        }
        self.finished |= choice["finish_reason"].is_string();
    }

    #[cfg(test)]
    fn finish(self) -> Result<(String, TokenUsage), String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if !self.done && !self.finished {
            return Err("Поток ответа прерван".into());
        }
        if self.answer.trim().is_empty() {
            return Err("Модель вернула пустой ответ".into());
        }
        Ok((self.answer.trim().into(), self.usage))
    }
}

impl Target {
    pub fn local(&self) -> bool {
        if self.profile.codex {
            return false;
        }
        let host = self
            .profile
            .url
            .trim()
            .split_once("://")
            .and_then(|(_, rest)| rest.split('/').next())
            .unwrap_or_default();
        ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|h| host == *h || host.strip_prefix(h).is_some_and(|s| s.starts_with(':')))
    }

    // LM Studio exposes vision capabilities outside its OpenAI-compatible API.
    // Missing metadata is not evidence that the model is text-only.
    fn check_vision(&self) -> Result<(), String> {
        if self.profile.name != "LM Studio" {
            return Ok(());
        }
        let Some(base) = self
            .profile
            .url
            .trim()
            .trim_end_matches('/')
            .strip_suffix("/v1")
        else {
            return Ok(());
        };
        let mut api = self.clone();
        api.profile.url = format!("{base}/api/v1");
        let Some(catalog) = api
            .http("models", None, |_| {})
            .ok()
            .and_then(|s| parse_json(&s).ok())
        else {
            return Ok(());
        };
        let models = catalog["models"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let model = self.profile.model.trim();
        if models
            .iter()
            .any(|m| m["key"] == model && m["capabilities"]["vision"] == false)
        {
            let alternative = models
                .iter()
                .find(|m| m["capabilities"]["vision"] == true)
                .and_then(|m| m["key"].as_str())
                .unwrap_or("модель с поддержкой изображений");
            return Err(format!("«{model}» не поддерживает изображения. Выберите {alternative} и отправьте сообщение ещё раз."));
        }
        Ok(())
    }

    /// One independent request, with no chat history, streaming or companion persona.
    pub fn isolated_completion(&self, instruction: &str, text: &str) -> Result<String, String> {
        if self.profile.codex {
            crate::codex_session::Session::with_tools(
                &self.profile,
                instruction,
                &Default::default(),
            )?
            .ask(text, &[], None)
            .map(|(answer, ..)| answer)
        } else {
            self.chat(&[], text, &[], instruction)
                .map(|(answer, _)| answer)
        }
    }

    fn http(
        &self,
        path: &str,
        body: Option<Value>,
        on_line: impl FnMut(&str),
    ) -> Result<String, String> {
        let url = endpoint(&self.profile.url)?;
        if url == crate::connections::SECRET_URL {
            return Err("Секретный DeepSeek API пока не подключён к VPS.".into());
        }
        let mut cmd = command("curl");
        cmd.args([
            "-q",
            "--silent",
            "--no-buffer",
            "--globoff",
            "--connect-timeout",
            "8",
            "--max-time",
            if body.is_some() { "150" } else { "15" },
            "--write-out",
            "\n%{http_code}",
            "--url",
            &format!("{url}/{path}"),
        ]);
        let mut config = String::new();
        // Avoid curl's config line length limit for large inline images.
        let raw_body = body.is_some() && self.key.is_empty();
        if !raw_body {
            cmd.args(["--config", "-"]);
        }
        if !self.key.is_empty() {
            if !self.key.bytes().all(|c| c.is_ascii_graphic()) {
                return Err("Некорректный ключ".into());
            }
            config.push_str(&format!(
                "header = {}\n",
                json!(format!("Authorization: Bearer {}", self.key))
            ));
        }
        if let Some(body) = body {
            if raw_body {
                cmd.args([
                    "--header",
                    "Content-Type: application/json",
                    "--data-binary",
                    "@-",
                ]);
                config = body.to_string();
            } else {
                config.push_str(&format!(
                    "header = \"Content-Type: application/json\"\ndata-raw = {}\n",
                    json!(body.to_string())
                ));
            }
        }
        let output = execute(cmd, config, 155, on_line)?;
        let (data, status) = output.rsplit_once('\n').ok_or("Нет HTTP-статуса")?;
        if !status.starts_with('2') {
            if self.local() && matches!(status, "400" | "422") {
                if let Some(reason) = rejection(data) {
                    return Err(reason.into());
                }
            }
            return Err(format!(
                "HTTP {status}. Проверьте адрес, модель и права доступа."
            ));
        }
        Ok(data.to_owned())
    }

    pub fn models(&self) -> Result<Vec<String>, String> {
        Ok(self.model_catalog()?.into_iter().map(|m| m.0).collect())
    }

    pub fn model_catalog(&self) -> Result<Vec<Model>, String> {
        if self.profile.codex {
            check_codex(&self.profile.url)?;
            let cmd = if self.profile.url.is_empty() {
                let mut cmd = codex();
                cmd.args(["debug", "models"]);
                cmd
            } else {
                remote_codex("models")
            };
            // Older CLI versions may support --model without a catalog command.
            let models = execute(cmd, String::new(), 15, |_| {}).map(|raw| catalog(&raw));
            if self.profile.is_alma() {
                use crate::connections::{ALMA_AI, ALMA_MODEL};
                let (_, levels) = models?.into_iter().find(|(id, _)| id == ALMA_MODEL)
                    .ok_or("Модель Alma AI недоступна на сервере.")?;
                return Ok(vec![(ALMA_AI.into(), levels)]);
            }
            return Ok(models.unwrap_or_default());
        }
        let response = parse_json(&self.http("models", None, |_| {})?)?;
        let mut models: Vec<_> = response["data"]
            .as_array()
            .ok_or("Нет списка моделей")?
            .iter()
            .filter_map(|m| m["id"].as_str())
            .filter(|id| {
                let name = id.rsplit('/').next().unwrap_or_default();
                !name.trim().is_empty()
                    && !name.starts_with("text-embedding-")
                    && !name.starts_with("nomic-embed-text")
                    && !name.starts_with("mxbai-embed-")
            })
            .map(String::from)
            .collect();
        models.sort();
        models.dedup();
        Ok(models.into_iter().map(|id| (id, vec![])).collect())
    }

    pub fn chat(
        &self,
        turns: &[(String, String)],
        text: &str,
        files: &[(String, String)],
        instruction: &str,
    ) -> Result<(String, Option<u64>), String> {
        self.complete_with(
            turns,
            text,
            files,
            instruction,
            None,
            &Default::default(),
            &mut |_, _| Err("Нет инструментов".into()),
        )
        .map(|(answer, usage)| (answer, usage.total))
    }

    pub(crate) fn complete_with(
        &self,
        turns: &[(String, String)],
        text: &str,
        files: &[(String, String)],
        instruction: &str,
        mut emit: Option<&mut dyn FnMut(StreamPart<'_>)>,
        tools: &crate::tools::ToolSet,
        call: &mut crate::tools::Caller<'_>,
    ) -> Result<(String, TokenUsage), String> {
        let mut messages = vec![];
        if !instruction.is_empty() {
            messages.push(json!({"role":"system","content":instruction}));
        }
        for (q, a) in turns.iter().skip(turns.len().saturating_sub(12)) {
            messages.push(json!({"role":"user","content":q}));
            messages.push(json!({"role":"assistant","content":a}));
        }
        let content = if files.is_empty() {
            json!(text)
        } else if self.local() {
            let content = crate::attachments::content(text, files)?;
            if content.is_array() {
                self.check_vision()?;
            }
            content
        } else {
            let mut parts = vec![json!({"type":"text","text":text})];
            for (name, url) in files {
                parts.push(if url.starts_with("data:image/") {
                    json!({"type":"image_url","image_url":{"url":url}})
                } else {
                    json!({"type":"file","file":{"filename":name,"file_data":url}})
                })
            }
            json!(parts)
        };
        messages.push(json!({"role":"user","content":content}));
        if self.profile.codex {
            return Err("Codex требует отдельной сессии".into());
        }
        if self.profile.model.trim().is_empty() {
            return Err("Выберите модель".into());
        }
        let mut payload =
            json!({"model":self.profile.model.trim(),"messages":messages,"stream":emit.is_some()});
        if emit.is_some() {
            payload["stream_options"] = json!({"include_usage":true});
        }
        if !self.profile.effort.is_empty() {
            payload["reasoning_effort"] = json!(self.profile.effort);
        }
        if let Some(t) = self.profile.temperature {
            payload["temperature"] = json!(t as f64 / 10.0)
        }
        if let Some(t) = self.profile.top_p {
            payload["top_p"] = json!(t as f64 / 100.0)
        }
        let compact = tools.compact && tools.functions.len() > 8;
        let mut discoveries = 0;
        let expected = crate::routing::expected(text, turns)
            .filter(|name| tools.functions.iter().any(|f| f["name"] == *name));
        let mut missed = expected;
        let mut attempted = false;
        let mut retried = false;
        let mut retried_empty = false;
        if !tools.functions.is_empty() {
            let schemas = if compact {
                crate::routing::schemas(&tools.functions, text, turns)
            } else {
                tools.functions.clone()
            };
            payload["tools"] = Value::Array(
                schemas
                    .iter()
                    .map(|f| json!({"type":"function","function":f}))
                    .collect(),
            );
        }
        let mut totals = TokenUsage::default();
        let mut first = true;
        let mut retried_options = false;
        loop {
            let mut stream = ChatStream::default();
            let mut hold = expected.is_some() || self.profile.model.to_lowercase().contains("qwen");
            let mut start = true;
            let body = self.http("chat/completions", Some(payload.clone()), |line| {
                if let Some(callback) = emit.as_mut() {
                    stream.read(line, &mut |part| {
                        if let StreamPart::Answer(delta) = part {
                            if start && delta.trim_start().starts_with('<') {
                                hold = true
                            }
                            start = false;
                            if hold {
                                return;
                            }
                        }
                        callback(part)
                    });
                }
            });
            // LM Studio can send the same error as an SSE event under HTTP 200.
            if first
                && !files.is_empty()
                && self.local()
                && stream.answer.is_empty()
                && stream.reasoning.is_empty()
                && stream.calls.is_empty()
                && (matches!(&body, Err(m) if m == CONTEXT_ERROR)
                    || stream.error.as_deref() == Some(CONTEXT_ERROR))
            {
                // Preserve the system prompt and every part of the current message.
                let messages = payload["messages"].as_array_mut().unwrap();
                let start = usize::from(!instruction.is_empty());
                let last = messages.len() - 1;
                let detail = if start < last {
                    messages.drain(start..last);
                    "Вложение не помещается вместе с историей. Повторяю без прошлых сообщений."
                } else if missed.is_none()
                    && payload.as_object_mut().unwrap().remove("tools").is_some()
                {
                    "Для вложения не хватает контекста. Повторяю без инструментов."
                } else {
                    return Err(CONTEXT_ERROR.into());
                };
                if let Some(cb) = emit.as_deref_mut() {
                    cb(StreamPart::Activity(
                        json!(crate::activity::Activity {
                            id: "unsupported".into(),
                            title: "Контекст модели".into(),
                            status: "error".into(),
                            detail: detail.into(),
                            ..Default::default()
                        })
                        .to_string(),
                    ));
                }
                continue;
            }
            // An unsupported reasoning option must not disable every function.
            if first
                && !stream.received
                && !retried_options
                && matches!(&body,Err(m) if m.starts_with("HTTP 400.")||m.starts_with("HTTP 422."))
            {
                retried_options = true;
                for k in ["reasoning_effort", "stream_options", "temperature", "top_p"] {
                    payload.as_object_mut().unwrap().remove(k);
                }
                continue;
            }
            // Some local servers reject the tools field. Never retry after a side effect or a streamed delta.
            let body = match body {
                Err(ref message)
                    if first
                        && !stream.received
                        && payload.get("tools").is_some()
                        && (message.starts_with("HTTP 400.")
                            || message.starts_with("HTTP 422.")) =>
                {
                    payload.as_object_mut().unwrap().remove("tools");
                    first = false;
                    if let Some(cb) = emit.as_deref_mut() {
                        cb(StreamPart::Activity(
                            json!(crate::activity::Activity {
                                id: "unsupported".into(),
                                title: "Инструменты".into(),
                                status: "error".into(),
                                detail: "Сервер отклонил запрос. Повторяю без инструментов.".into(),
                                ..Default::default()
                            })
                            .to_string(),
                        ));
                    }
                    continue;
                }
                Err(message)
                    if !files.is_empty()
                        && self.local()
                        && (message.starts_with("HTTP 400.")
                            || message.starts_with("HTTP 422.")) =>
                {
                    return Err(if payload["messages"].as_array().and_then(|m| m.last())
                        .is_some_and(|m| m["content"].is_array()) {
                        "Сервер отклонил изображение. Проверьте поддержку изображений у выбранной модели и размер контекста."
                    } else {
                        "Сервер отклонил сообщение с файлом. Попробуйте сократить документ или увеличить контекст модели."
                    }.into());
                }
                result => result?,
            };
            first = false;
            let (message, usage) = if stream.received {
                if let Some(error) = stream.error {
                    return Err(error);
                }
                if !stream.finished && !stream.done {
                    return Err("Поток вызова прерван".into());
                }
                let (thought, answer) = split_thought(&stream.answer);
                if !thought.is_empty() && stream.reasoning.is_empty() {
                    if let Some(cb) = emit.as_deref_mut() {
                        cb(StreamPart::Reasoning(thought))
                    }
                }
                let mut message = json!({"role":"assistant","content":answer,"tool_calls":stream.calls.into_values().collect::<Vec<_>>()});
                if !stream.reasoning.is_empty() {
                    message["reasoning_content"] = json!(stream.reasoning);
                }
                (message, stream.usage)
            } else {
                // Some compatible servers ignore stream=true and return one JSON object.
                let response = parse_json(&body)?;
                if let (Some(callback), Some(text)) = (
                    emit.as_mut(),
                    reasoning_text(&response["choices"][0]["message"]),
                ) {
                    callback(StreamPart::Reasoning(text));
                }
                let mut usage = TokenUsage::default();
                usage.update_http(&response["usage"]);
                (response["choices"][0]["message"].clone(), usage)
            };
            totals.add(usage);
            let Some(calls) = message["tool_calls"].as_array().filter(|c| !c.is_empty()) else {
                if let Some(key) =
                    missed.filter(|_| !retried && !attempted && payload.get("tools").is_some())
                {
                    retried = true;
                    let schema = tools.functions.iter().find(|f| f["name"] == key).unwrap();
                    payload["tools"] = json!([{"type":"function","function":schema}]);
                    payload["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":format!("Для выполнения запроса вызови {key} сейчас. Не обещай сделать это позже.")}));
                    continue;
                }
                let (thought, answer) =
                    split_thought(message["content"].as_str().unwrap_or_default().trim());
                if !thought.is_empty() {
                    if let Some(cb) = emit.as_deref_mut() {
                        cb(StreamPart::Reasoning(thought))
                    }
                }
                if answer.is_empty() && !retried_empty && !retried && !attempted && tools.enabled()
                {
                    retried_empty = true;
                    payload["messages"].as_array_mut().unwrap().push(json!({"role":"user","content":"Верни ответ или вызови подходящую функцию."}));
                    continue;
                }
                if missed.is_some() && !attempted {
                    return Ok((
                        "Модель не вызвала нужную команду. Действие не выполнено.".into(),
                        totals,
                    ));
                }
                if hold && expected.is_none() && !answer.is_empty() {
                    if let Some(cb) = emit.as_deref_mut() {
                        cb(StreamPart::Answer(answer))
                    }
                }
                return if answer.is_empty() {
                    Err("Модель вернула пустой ответ".into())
                } else {
                    Ok((answer.into(), totals))
                };
            };
            if payload.get("tools").is_none() {
                return Err("Провайдер запросил отключённый инструмент".into());
            }
            if calls.len() > crate::tools::LIMIT {
                return Err("Слишком много вызовов".into());
            }
            payload["messages"]
                .as_array_mut()
                .unwrap()
                .push(message.clone());
            let mut images = vec![];
            for item in calls {
                let id = item["id"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .ok_or("Нет ID вызова")?;
                let f = &item["function"];
                let args = match f["arguments"].as_str() {
                    Some(s) => {
                        serde_json::from_str(s).map_err(|_| "Повреждены аргументы инструмента")?
                    }
                    None => f["arguments"].clone(),
                };
                let name = f["name"].as_str().ok_or("Нет имени инструмента")?;
                let output = if compact && name == "tool_search" {
                    discoveries += 1;
                    if discoveries > 3 {
                        return Err("Не удалось выбрать инструмент".into());
                    }
                    let query = args["names"].as_str().unwrap_or("");
                    let mut found = vec![];
                    let schema = payload["tools"].as_array_mut().ok_or("Нет каталога")?;
                    for fun in &tools.functions {
                        let key = fun["name"].as_str().unwrap_or("");
                        if query.split([',', ' ']).any(|k| k == key)
                            || crate::routing::relevant(query, &[], key)
                        {
                            found.push(key);
                            if !schema.iter().any(|v| v["function"]["name"] == key) {
                                schema.push(json!({"type":"function","function":fun}))
                            }
                        }
                    }
                    crate::tools::ToolOutput {
                        success: !found.is_empty(),
                        text: format!("Подключены функции {}. Вызови нужную.", found.join(", ")),
                        image: None,
                    }
                } else {
                    attempted = true;
                    if missed == Some(name) {
                        missed = None
                    }
                    call(name, args)?
                };
                payload["messages"].as_array_mut().unwrap().push(json!({"role":"tool","tool_call_id":id,"content":json!({"success":output.success,"result":output.text}).to_string()}));
                if let Some(url) = output.image {
                    images.push(json!({"type":"image_url","image_url":{"url":url}}));
                }
            }
            if !images.is_empty() {
                payload["messages"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"role":"user","content":images}));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn streaming_keeps_reasoning_separate_from_answer() {
        let mut stream = ChatStream::default();
        let mut text = String::new();
        let mut reasoning = String::new();
        for line in [
            r#"data: {"choices":[{"delta":{"reasoning_content":"hidden"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"Ответ"}}]}"#,
            r#"data: {"choices":[],"usage":{"completion_tokens":345,"completion_tokens_details":{"reasoning_tokens":332}}}"#,
            "data: [DONE]",
        ] {
            stream.read(line, &mut |part| match part {
                StreamPart::Answer(s) => text.push_str(s),
                StreamPart::Reasoning(s) => reasoning.push_str(s),
                StreamPart::Activity(_) | StreamPart::Generated(_) => unreachable!(),
            });
        }
        let (answer, usage) = stream.finish().unwrap();
        assert_eq!(text, "Ответ");
        assert_eq!(reasoning, "hidden");
        assert_eq!(answer, text);
        assert_eq!(usage.total, Some(345));
        assert_eq!(usage.reasoning, Some(332));
    }

    #[test]
    fn catalog_retains_levels() {
        let v = catalog(
            r#"{"models":[{"slug":"a","visibility":"list","supported_reasoning_levels":[{"effort":"high"},{"effort":"xhigh"}]},{"slug":"b","visibility":"list"}]}"#,
        );
        assert_eq!(v[0].1, ["high", "xhigh"]);
        assert!(v[1].1.is_empty());
    }
    #[test]
    fn visible_models_only() {
        let models = catalog_models(
            r#"{"models":[{"slug":"demo","visibility":"list"},{"slug":"internal","visibility":"hide"}]}"#,
        );
        assert_eq!(models, ["demo"]);
    }
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    #[test]
    fn rejects_insecure_or_embedded_credentials() {
        for url in [
            "http://localhost.example.com/v1",
            "http://127.0.0.1:12@host/v1",
            "https://host?key=test",
            "https://host\nheader",
        ] {
            assert!(endpoint(url).is_err());
        }
    }

    #[test]
    fn attachment_retry_preserves_file_and_instruction() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut target = Target::default();
        target.profile.url = format!("http://{}/v1", server.local_addr().unwrap());
        target.profile.model = "demo".into();
        let server = std::thread::spawn(move || {
            for attempt in 0..4 {
                let (mut socket, _) = server.accept().unwrap();
                let mut reader = BufReader::new(&socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
                }
                let size = headers
                    .lines()
                    .find_map(|s| s.strip_prefix("Content-Length: "))
                    .unwrap();
                let mut bytes = vec![0; size.parse().unwrap()];
                reader.read_exact(&mut bytes).unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                let messages = body["messages"].as_array().unwrap();
                assert_eq!(messages.len(), if attempt % 2 == 0 { 4 } else { 2 });
                assert_eq!(messages[0]["content"], "Правило");
                let prompt = messages.last().unwrap()["content"].as_str().unwrap();
                assert!(prompt.contains("CODE-319") && prompt.contains("Вопрос"));
                if attempt == 2 {
                    let error = json!({"error":{"message":"request exceeds the available context size (2304 tokens)"}});
                    write!(socket,"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\n\r\nevent: error\ndata: {error}\n\n").unwrap();
                    continue;
                }
                let (status, data) = if attempt == 0 {
                    (
                        "400 Bad Request",
                        json!({"error":"request (3016 tokens) exceeds the available context size (2304 tokens)"}),
                    )
                } else {
                    (
                        "200 OK",
                        json!({"choices":[{"message":{"content":"Принято"}}]}),
                    )
                };
                write!(socket,"HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{data}").unwrap();
            }
        });
        let file = (
            "note.txt".into(),
            "data:text/plain;base64,Q09ERS0zMTk=".into(),
        );
        let result = target
            .chat(
                &[("a".into(), "b".into())],
                "Вопрос",
                std::slice::from_ref(&file),
                "Правило",
            )
            .unwrap();
        assert_eq!(result.0, "Принято");
        let result = target
            .complete_with(
                &[("a".into(), "b".into())],
                "Вопрос",
                &[file],
                "Правило",
                Some(&mut |_| {}),
                &Default::default(),
                &mut |_, _| unreachable!(),
            )
            .unwrap();
        assert_eq!(result.0, "Принято");
        server.join().unwrap();
    }

    #[test]
    fn local_api_round_trip() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = Target {
            profile: Profile {
                url: format!("http://{}/v1", server.local_addr().unwrap()),
                model: "demo".into(),
                ..Default::default()
            },
            key: "test-token".into(),
        };
        let test_server = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut stream, _) = server.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).unwrap(), 0)
                }
                assert!(headers.contains("Authorization: Bearer test-token"));
                let response = if i == 0 {
                    assert!(headers.starts_with("GET /v1/models "));
                    json!({"data":[
                        {"id":"demo"}, {"id":"demo"}, {"id":""},
                        {"id":"text-embedding-nomic-embed-text-v1.5"},
                        {"id":"nomic-embed-text:latest"}, {"id":"org/mxbai-embed-large"}
                    ]})
                } else {
                    assert!(headers.starts_with("POST /v1/chat/completions "));
                    let len = headers
                        .lines()
                        .find_map(|s| s.strip_prefix("Content-Length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    let mut data = vec![0; len];
                    reader.read_exact(&mut data).unwrap();
                    let req: Value = serde_json::from_slice(&data).unwrap();
                    assert_eq!(req["model"], "demo");
                    assert_eq!(
                        req["messages"][0],
                        json!({"role":"system","content":"Правило"})
                    );
                    assert_eq!(req["messages"][2]["content"], "Привет");
                    assert_eq!(req["messages"][3]["content"], "Тест \"раз\"\nдва");
                    json!({"choices":[{"message":{"content":"Готово"}}]})
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
        });
        assert_eq!(target.models().unwrap(), ["demo"]);
        assert_eq!(
            target
                .chat(
                    &[("Здравствуй".into(), "Привет".into())],
                    "Тест \"раз\"\nдва",
                    &[],
                    "Правило"
                )
                .unwrap(),
            ("Готово".to_string(), None)
        );
        test_server.join().unwrap();
    }
}
