use crate::provider::{check_login, codex};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

pub struct Session {
    effort: String,
    child: Child,
    rx: mpsc::Receiver<Value>,
    thread: String,
    dir: PathBuf,
    id: u64,
}

impl Drop for Session {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir(&self.dir);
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

impl Session {
    pub fn start(model: &str, effort: &str, instruction: &str) -> Result<Self, String> {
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
                "web_search=\"disabled\"",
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
        let mut session = Self {
            effort: effort.into(),
            child,
            rx,
            dir,
            thread: String::new(),
            id: 0,
        };
        session.rpc(
            "initialize",
            json!({"clientInfo":{"name":"ai_mate","version":"0.1.0"}}),
        )?;
        session.write(json!({"method":"initialized"}))?;
        let result = session.rpc("thread/start", options(model, instruction))?;
        session.thread = result["thread"]["id"]
            .as_str()
            .ok_or("Нет идентификатора сессии Codex")?
            .into();
        Ok(session)
    }
    fn write(&mut self, v: Value) -> Result<(), String> {
        let pipe = self.child.stdin.as_mut().unwrap();
        writeln!(pipe, "{v}")
            .and_then(|_| pipe.flush())
            .map_err(|_| "Нет связи с Codex".into())
    }
    fn next(&mut self, end: Instant) -> Result<Value, String> {
        let event = self
            .rx
            .recv_timeout(end.saturating_duration_since(Instant::now()))
            .map_err(|err| match err {
                mpsc::RecvTimeoutError::Disconnected => {
                    "Codex завершился. Проверьте версию CLI и вход."
                }
                mpsc::RecvTimeoutError::Timeout => "Время ожидания Codex истекло.",
            })?;
        if event.get("method").is_some() && event.get("id").is_some() {
            self.write(
                json!({"id":event["id"],"error":{"code":-32601,"message":"Unsupported in chat"}}),
            )?;
        }
        Ok(event)
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<Value, String> {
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
        }
    }
    pub fn ask(
        &mut self,
        text: &str,
        files: &[(String, String)],
        mut emit: impl FnMut(&str),
    ) -> Result<(String, Option<u64>), String> {
        let mut tokens = None;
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
        let turn = self.rpc("turn/start", params)?;
        let end = Instant::now() + Duration::from_secs(180);
        let mut answer = String::new();
        loop {
            let v = self.next(end)?;
            let p = &v["params"];
            if p["threadId"] != self.thread {
                continue;
            }
            match v["method"].as_str().unwrap_or_default() {
                "thread/tokenUsage/updated" if p["turnId"] == turn["turn"]["id"] => {
                    tokens = p["tokenUsage"]["last"]["outputTokens"].as_u64();
                }
                "item/agentMessage/delta" if p["turnId"] == turn["turn"]["id"] => {
                    if let Some(delta) = p["delta"].as_str() {
                        answer.push_str(delta);
                        emit(delta)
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
                    if p["turn"]["status"] != "completed" || answer.trim().is_empty() {
                        return Err(p["turn"]["error"]["message"]
                            .as_str()
                            .unwrap_or("Codex не вернул ответ")
                            .into());
                    }
                    return Ok((answer, tokens));
                }
                _ => {}
            }
        }
    }
}

#[test]
fn explicit_and_automatic_model() {
    assert_eq!(options("", "Тон")["developerInstructions"], "Тон");
    assert!(options("", "test").get("model").is_none());
    assert_eq!(options(" demo ", "test")["model"], "demo");
}
