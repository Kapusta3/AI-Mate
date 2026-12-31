use crate::provider::{check_login, codex, codex_endpoint, StreamPart, Target, TokenUsage};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

// The app-server reserves "mcp" even when its own servers are disabled.
// Keep AI Mate's persisted permission key independent of the wire name.
fn codex_name(name: &str) -> &str {
    match name {
        "mcp" => "mate_connector",
        other => other,
    }
}
fn local_name(name: &str) -> &str {
    match name {
        "mate_connector" => "mcp",
        other => other,
    }
}

pub struct Session {
    effort: String,
    transport: Transport,
    thread: String,
    id: u64,
}

enum Transport {
    Local {
        child: Child,
        rx: mpsc::Receiver<Value>,
        dir: PathBuf,
    },
    Alma(Box<crate::alma::Connection>),
}

impl Drop for Transport {
    fn drop(&mut self) {
        if let Self::Local { child, dir, .. } = self {
            drop(child.stdin.take());
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir(dir);
        }
    }
}

fn options(model: &str, instruction: &str) -> Value {
    let mut params = json!({
    "ephemeral":true,"sandbox":"read-only","approvalPolicy":"never","modelProvider":"openai",
    "developerInstructions":instruction,
    "config":{"web_search":"disabled","mcp_servers":{},"features":{"shell_tool":false,"apps":false,"plugins":false}}
    });
    if !model.trim().is_empty() {
        params["model"] = json!(model.trim());
    }
    params
}

// Codex can send a summary as deltas, as a completed item, or both.
#[derive(Default)]
struct Summaries {
    parts: Vec<(String, u64, String)>,
}

impl Summaries {
    fn push(&mut self, id: &str, index: u64, text: &str, emit: &mut dyn FnMut(StreamPart<'_>)) {
        if text.is_empty() {
            return;
        }
        if let Some((_, _, current)) = self
            .parts
            .iter_mut()
            .find(|(key, n, _)| key == id && *n == index)
        {
            current.push_str(text);
        } else {
            if !self.parts.is_empty() {
                emit(StreamPart::Reasoning("\n\n"));
            }
            self.parts.push((id.to_owned(), index, text.to_owned()));
        }
        emit(StreamPart::Reasoning(text));
    }

    fn completed(&mut self, item: &Value, emit: &mut dyn FnMut(StreamPart<'_>)) {
        let Some(id) = item["id"].as_str() else {
            return;
        };
        let Some(parts) = item["summary"].as_array() else {
            return;
        };
        for (i, part) in parts.iter().enumerate() {
            let Some(text) = part.as_str().filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            if let Some((_, _, current)) = self
                .parts
                .iter_mut()
                .find(|(key, n, _)| key == id && *n == i as u64)
            {
                if let Some(suffix) = text
                    .strip_prefix(current.as_str())
                    .filter(|s| !s.is_empty())
                {
                    emit(StreamPart::Reasoning(suffix));
                }
                if !current.starts_with(text) {
                    *current = text.to_owned();
                }
            } else {
                self.push(id, i as u64, text, emit);
            }
        }
    }

    fn finish(mut self, turn: &Value, emit: Option<&mut dyn FnMut(StreamPart<'_>)>) -> String {
        if let Some(callback) = emit {
            for item in turn["items"].as_array().into_iter().flatten() {
                if item["type"] == "reasoning" {
                    self.completed(item, callback);
                }
            }
        }
        self.parts
            .into_iter()
            .map(|(_, _, text)| text)
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl Session {
    fn local(tools: &crate::tools::ToolSet) -> Result<Transport, String> {
        check_login()?;
        let dir = std::env::temp_dir().join(format!("ai-mate-chat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|_| "Не удалось создать временную папку")?;
        let mut child = codex()
            .current_dir(&dir)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .env_remove("OPENAI_BASE_URL")
            .args([
                "app-server",
                "--listen",
                "stdio://",
                "--disable",
                "shell_tool",
                "--disable",
                "apps",
                "--disable",
                "plugins",
                "-c",
                "forced_login_method=\"chatgpt\"",
                "-c",
                if tools.native_web {
                    "web_search=\"live\""
                } else {
                    "web_search=\"disabled\""
                },
                "-c",
                "mcp_servers={}",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Не удалось запустить Codex")?;
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line) {
                    if tx.send(value).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Transport::Local { child, rx, dir })
    }
    pub fn with_tools(
        target: &Target,
        instruction: &str,
        tools: &crate::tools::ToolSet,
    ) -> Result<Self, String> {
        let profile = &target.profile;
        let transport = if codex_endpoint(&profile.url)?.is_empty() {
            Self::local(tools)?
        } else {
            let action = if tools.native_web { "web" } else { "chat" };
            Transport::Alma(Box::new(crate::alma::Connection::open(
                &target.key,
                action,
            )?))
        };
        let mut session = Self {
            effort: profile.effort.clone(),
            transport,
            thread: String::new(),
            id: 0,
        };
        session.rpc(
            "initialize",
            json!({"clientInfo":{"name":"ai_mate","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":!tools.functions.is_empty()}}),
        )?;
        session.write(json!({"method":"initialized"}))?;
        let mut params = options(profile.codex_model(), instruction);
        if tools.native_web {
            params["config"]["web_search"] = json!("live");
        }
        if !tools.functions.is_empty() {
            params["dynamicTools"]=Value::Array(tools.functions.iter().map(|f|json!({
                "type":"function","name":codex_name(f["name"].as_str().unwrap_or_default()),"description":f["description"],"inputSchema":f["parameters"]
            })).collect());
        }
        let result = session.rpc("thread/start", params)?;
        if profile.is_alma() && result["model"] != crate::connections::ALMA_MODEL {
            return Err("Сервер не подтвердил модель Alma AI.".into());
        }
        session.thread = result["thread"]["id"]
            .as_str()
            .ok_or("Нет идентификатора сессии Codex")?
            .into();
        Ok(session)
    }
    fn write(&mut self, v: Value) -> Result<(), String> {
        let pipe = match &mut self.transport {
            Transport::Alma(conn) => return conn.write(&v),
            Transport::Local { child, .. } => child.stdin.as_mut().unwrap(),
        };
        writeln!(pipe, "{v}")
            .and_then(|_| pipe.flush())
            .map_err(|_| "Нет связи с Codex".into())
    }
    fn next(&mut self, end: Instant) -> Result<Value, String> {
        let event = match &mut self.transport {
            Transport::Alma(conn) => conn.next(end)?,
            Transport::Local { rx, .. } => rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .map_err(|err| match err {
                    mpsc::RecvTimeoutError::Disconnected => {
                        "Codex завершился. Проверьте версию CLI и вход."
                    }
                    mpsc::RecvTimeoutError::Timeout => "Время ожидания Codex истекло.",
                })?,
        };
        if event.get("method").is_some()
            && event.get("id").is_some()
            && event["method"] != "item/tool/call"
        {
            self.write(
                json!({"id":event["id"],"error":{"code":-32601,"message":"Unsupported in chat"}}),
            )?;
        }
        Ok(event)
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.rpc_with_events(method, params, |_| {})
    }
    fn rpc_with_events(
        &mut self,
        method: &str,
        params: Value,
        mut on_event: impl FnMut(Value),
    ) -> Result<Value, String> {
        self.id += 1;
        self.write(json!({"id":self.id,"method":method,"params":params}))?;
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let v = self.next(end)?;
            if v["id"] == self.id && v.get("method").is_none() {
                if let Some(msg) = v["error"]["message"].as_str() {
                    return Err(format!("Codex: {msg}"));
                }
                return Ok(v["result"].clone());
            }
            on_event(v);
        }
    }
    pub fn ask(
        &mut self,
        text: &str,
        files: &[(String, String)],
        emit: Option<&mut dyn FnMut(StreamPart<'_>)>,
    ) -> Result<(String, TokenUsage, String), String> {
        self.ask_with(
            text,
            files,
            emit,
            &mut |_, _| Err("Нет инструментов".into()),
        )
    }
    pub fn ask_with(
        &mut self,
        text: &str,
        files: &[(String, String)],
        mut emit: Option<&mut dyn FnMut(StreamPart<'_>)>,
        call: &mut crate::tools::Caller<'_>,
    ) -> Result<(String, TokenUsage, String), String> {
        let mut usage = TokenUsage::default();
        let mut input = vec![json!({"type":"text","text":text})];
        for (_, url) in files {
            if !url.starts_with("data:image/") {
                return Err("Codex принимает изображения и текст. Для других файлов выберите совместимый HTTP-профиль.".into());
            }
            input.push(json!({"type":"image","url":url}))
        }
        let mut params = json!({"threadId":self.thread,"input":input});
        if !self.effort.is_empty() {
            params["effort"] = json!(self.effort);
        }
        if emit.is_some() && self.effort != "none" {
            params["summary"] = json!("auto");
        }
        let mut summaries = Summaries::default();
        // A notification can race the turn/start response. Filter it by turn ID once known.
        let mut early = std::collections::VecDeque::new();
        let turn = self.rpc_with_events("turn/start", params, |v| early.push_back(v))?;
        let mut end = Instant::now() + Duration::from_secs(180);
        let mut answer = String::new();
        let mut generated = false;
        loop {
            let v = match early.pop_front() {
                Some(v) => v,
                None => self.next(end)?,
            };
            let p = &v["params"];
            if v["method"] == "item/tool/call" && v.get("id").is_some() {
                if p["threadId"] != self.thread || p["turnId"] != turn["turn"]["id"] {
                    self.write(
                        json!({"id":v["id"],"error":{"code":-32602,"message":"Inactive turn"}}),
                    )?;
                    continue;
                }
                let start = Instant::now();
                let result = call(
                    local_name(p["tool"].as_str().unwrap_or_default()),
                    p["arguments"].clone(),
                )?;
                end += start.elapsed();
                let mut items = vec![json!({"type":"inputText","text":result.text})];
                if let Some(url) = result.image {
                    items.push(json!({"type":"inputImage","imageUrl":url}));
                }
                self.write(
                    json!({"id":v["id"],"result":{"success":result.success,"contentItems":items}}),
                )?;
                continue;
            }
            if p["threadId"] != self.thread {
                continue;
            }
            match v["method"].as_str().unwrap_or_default() {
                method @ ("item/started" | "item/completed")
                    if p["turnId"] == turn["turn"]["id"] && p["item"]["type"] == "webSearch" =>
                {
                    let item = &p["item"];
                    let url = item["action"]["url"].as_str().unwrap_or("");
                    let query = item["query"].as_str().unwrap_or("");
                    let event = crate::activity::Activity {
                        id: item["id"].as_str().unwrap_or("web").into(),
                        key:if url.is_empty(){"search_web"}else{"read_page"}.into(),
                        outcome:String::new(), elapsed_ms:0,
                        title: if url.is_empty() {
                            "Веб-поиск"
                        } else {
                            "Чтение страницы"
                        }
                        .into(),
                        detail: if url.is_empty() { query } else { url }.into(),
                        status: if method == "item/started" {
                            "running"
                        } else {
                            "done"
                        }
                        .into(),
                        sources: if url.starts_with("https://") {
                            vec![(url.into(), url.into())]
                        } else {
                            vec![]
                        },
                    };
                    if let Some(cb) = emit.as_deref_mut() {
                        cb(StreamPart::Activity(json!(event).to_string()))
                    }
                }
                "thread/tokenUsage/updated" if p["turnId"] == turn["turn"]["id"] => {
                    let last = &p["tokenUsage"]["last"];
                    if last.is_object() {
                        usage.add(TokenUsage {
                            total: last["outputTokens"].as_u64(),
                            reasoning: last["reasoningOutputTokens"].as_u64(),
                            input_tokens: last["inputTokens"].as_u64(),
                            cached_tokens: last["cachedInputTokens"].as_u64(),
                            context_tokens: last["totalTokens"].as_u64(),
                            ..Default::default()
                        });
                    }
                }
                "item/reasoning/summaryTextDelta" if p["turnId"] == turn["turn"]["id"] => {
                    if let (Some(callback), Some(id), Some(text)) = (
                        emit.as_deref_mut(),
                        p["itemId"].as_str(),
                        p["delta"].as_str(),
                    ) {
                        summaries.push(
                            id,
                            p["summaryIndex"].as_u64().unwrap_or_default(),
                            text,
                            callback,
                        );
                    }
                }
                "item/completed"
                    if p["turnId"] == turn["turn"]["id"] && p["item"]["type"] == "reasoning" =>
                {
                    if let Some(callback) = emit.as_deref_mut() {
                        summaries.completed(&p["item"], callback);
                    }
                }
                "item/started" if p["turnId"] == turn["turn"]["id"] && p["item"]["type"] == "imageGeneration" => {
                    end = Instant::now() + Duration::from_secs(600);
                }
                "item/completed" if p["turnId"] == turn["turn"]["id"] && p["item"]["type"] == "imageGeneration" => {
                    let item = &p["item"];
                    if let Some(cb) = emit.as_deref_mut() {
                        let data = item["result"].as_str().filter(|s| !s.is_empty())
                            .or_else(|| item["savedPath"].as_str()).unwrap_or_default();
                        cb(StreamPart::Generated(data.into()));
                        generated = true;
                    }
                }
                "item/agentMessage/delta" if p["turnId"] == turn["turn"]["id"] => {
                    if let Some(delta) = p["delta"].as_str() {
                        answer.push_str(delta);
                        if let Some(callback) = emit.as_deref_mut() {
                            callback(StreamPart::Answer(delta));
                        }
                    }
                }
                "item/completed"
                    if p["turnId"] == turn["turn"]["id"] && p["item"]["type"] == "agentMessage" =>
                {
                    if let Some(full) = p["item"]["text"].as_str() {
                        answer = full.into()
                    }
                }
                "turn/completed" if p["turn"]["id"] == turn["turn"]["id"] => {
                    if generated && answer.trim().is_empty() { answer = "Изображение".into(); }
                    if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                        return Err(p["turn"]["error"]["message"]
                            .as_str()
                            .unwrap_or("Codex не вернул ответ")
                            .into());
                    }
                    return Ok((answer, usage, summaries.finish(&p["turn"], emit)));
                }
                _ => {}
            }
        }
    }
}

#[test]
fn summaries_are_not_duplicated_or_mixed_with_content() {
    let mut parts = Summaries::default();
    let mut text = String::new();
    let mut emit = |part: StreamPart<'_>| match part {
        StreamPart::Reasoning(s) => text.push_str(s),
        StreamPart::Generated(_) | StreamPart::Activity(_) | StreamPart::Answer(_) => panic!("unexpected answer"),
    };
    parts.push("a", 0, "On", &mut emit);
    parts.completed(
        &json!({"id":"a","summary":["One","Two"],"content":["private"]}),
        &mut emit,
    );
    let turn = json!({"items":[
        {"type":"reasoning","id":"a","summary":["One","Two"]},
        {"type":"agentMessage","id":"other","text":"Answer"},
        {"type":"reasoning","id":"b","summary":["Three"]}
    ]});
    let saved = parts.finish(&turn, Some(&mut emit));
    assert_eq!(text, "One\n\nTwo\n\nThree");
    assert_eq!(saved, text);
}

#[test]
fn summary_only_in_final_turn_or_absent() {
    let mut emit = |_: StreamPart<'_>| {};
    for (parts, expected) in [(json!([]), ""), (json!(["Final only"]), "Final only")] {
        let turn = json!({"items":[{"id":"r","type":"reasoning","summary":parts}]});
        assert_eq!(
            Summaries::default().finish(&turn, Some(&mut emit)),
            expected
        );
    }
}

#[test]
fn explicit_and_automatic_model() {
    assert_eq!(options("", "Тон")["developerInstructions"], "Тон");
    assert!(options("", "test").get("model").is_none());
    assert_eq!(options(" demo ", "test")["model"], "demo");
}

#[test]
fn connector_uses_an_unreserved_wire_name() {
    assert_ne!(codex_name("mcp"), "mcp");
    for name in ["mcp", "emotion", "weather", "read_page"] {
        assert_eq!(local_name(codex_name(name)), name);
    }
}
