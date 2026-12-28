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

fn execute(mut cmd: Command, input: String, timeout: u64, mut on_line: impl FnMut(&str)) -> Result<String, String> {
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

/// Output tokens include reasoning. Missing detail is different from zero reasoning.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default, rename = "tokens", skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(default, rename = "reasoning_tokens", skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<u64>,
}

impl TokenUsage {
    fn update_http(&mut self, usage: &Value) {
        if let Some(total) = usage["completion_tokens"].as_u64() {
            self.total = Some(total);
        }
        if let Some(reasoning) = usage["completion_tokens_details"]["reasoning_tokens"].as_u64() {
            self.reasoning = Some(reasoning);
        }
    }
}

pub(crate) enum StreamPart<'a> {
    Answer(&'a str),
    Reasoning(&'a str),
}

fn reasoning_text(message: &Value) -> Option<&str> {
    ["reasoning_content", "reasoning"].into_iter()
        .find_map(|field| message[field].as_str().filter(|s| !s.is_empty()))
}

#[derive(Default)]
struct ChatStream {
    received: bool,
    done: bool,
    finished: bool,
    answer: String,
    usage: TokenUsage,
    error: Option<String>,
}

impl ChatStream {
    fn read(&mut self, line: &str, emit: &mut dyn FnMut(StreamPart<'_>)) {
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return };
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
                self.error = Some("Провайдер прервал генерацию ответа".into());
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
            emit(StreamPart::Reasoning(text));
        }
        if let Some(delta) = choice["delta"]["content"].as_str().filter(|s| !s.is_empty()) {
            self.answer.push_str(delta);
            emit(StreamPart::Answer(delta));
        }
        self.finished |= choice["finish_reason"].is_string();
    }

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
    /// One independent request, with no chat history, streaming or companion persona.
    pub fn isolated_completion(&self, instruction: &str, text: &str) -> Result<String, String> {
        if self.profile.codex {
            crate::codex_session::Session::start(&self.profile.model, &self.profile.effort, instruction)?
                .ask(text, &[], None).map(|(answer, ..)| answer)
        } else {
            self.chat(&[], text, &[], instruction).map(|(answer, _)| answer)
        }
    }

    fn http(&self, path: &str, body: Option<Value>, on_line: impl FnMut(&str)) -> Result<String, String> {
        let url = endpoint(&self.profile.url)?;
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
            "--config",
            "-",
        ]);
        let mut config = String::new();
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
            config.push_str(&format!(
                "header = \"Content-Type: application/json\"\ndata-raw = {}\n",
                json!(body.to_string())
            ));
        }
        let output = execute(cmd, config, 155, on_line)?;
        let (data, status) = output.rsplit_once('\n').ok_or("Нет HTTP-статуса")?;
        if !status.starts_with('2') {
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
            check_login()?;
            let mut cmd = codex();
            cmd.args(["debug", "models"]);
            // Older CLI versions may support --model without a catalog command.
            return Ok(execute(cmd, String::new(), 15, |_| {})
                .map(|raw| catalog(&raw))
                .unwrap_or_default());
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
        self.complete(turns, text, files, instruction, None)
            .map(|(answer, usage)| (answer, usage.total))
    }

    pub(crate) fn complete(
        &self,
        turns: &[(String, String)],
        text: &str,
        files: &[(String, String)],
        instruction: &str,
        mut emit: Option<&mut dyn FnMut(StreamPart<'_>)>,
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
        let mut stream = ChatStream::default();
        let body = self.http("chat/completions", Some(payload), |line| {
            if let Some(callback) = emit.as_mut() {
                stream.read(line, callback);
            }
        })?;
        if stream.received {
            return stream.finish();
        }
        // Some compatible servers ignore stream=true and return one JSON object.
        let response = parse_json(&body)?;
        if let (Some(callback), Some(text)) = (emit, reasoning_text(&response["choices"][0]["message"])) {
            callback(StreamPart::Reasoning(text));
        }
        let answer = response["choices"][0]["message"]["content"].as_str().unwrap_or_default();
        if answer.trim().is_empty() {
            return Err("Модель вернула пустой ответ".into());
        }
        let mut usage = TokenUsage::default();
        usage.update_http(&response["usage"]);
        Ok((answer.trim().into(), usage))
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
