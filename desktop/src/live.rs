//! Opt-in smoke test. Use a disposable APPDATA and overlay, never the main profile.
//! AI_MATE_LIVE_EXE points to the built client. AI_MATE_LIVE_MODEL selects
//! the model, AI_MATE_LIVE_PROVIDER is "codex" or "lmstudio".
use super::*;
use assistant_tools::{configure, tool_decision};
use api::catalog::{Access, ApprovalMode, CATALOG};
use protocol::{Request,Reply};
use serde_json::json;
type Channel = tauri::ipc::Channel<Reply>;
use std::env::var;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
#[ignore = "uses real models, network and a disposable running overlay"]
fn chat_tools() {
    let provider = var("AI_MATE_LIVE_PROVIDER").unwrap();
    let codex = match provider.as_str() {
        "codex" => true,
        "lmstudio" => false,
        _ => panic!("invalid provider"),
    };
    let root = std::path::PathBuf::from(var("APPDATA").unwrap());
    assert!(
        root.ends_with("ai-mate-tools-fixture") && !root.join("AI Mate/connections.json").exists()
    );
    let mut target = Target::default();
    target.profile.name = provider.clone();
    target.profile.model = var("AI_MATE_LIVE_MODEL").unwrap();
    target.profile.codex = codex;
    if !codex {
        target.profile.url = "http://127.0.0.1:1234/v1".into();
    }
    let mut g = General::default();
    g.tools.mode = ApprovalMode::Auto;
    let folder = root.join("sample");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("mint.txt"), "Test code: MINT-724").unwrap();
    g.folder = folder.display().to_string();
    for key in ["find_files", "read_file", "recall", "timer", "remind"] {
        g.tools.rules.insert(key.into(), Access::Allow);
    }
    for key in ["computer", "mcp", "launch", "media", "add_note"] {
        g.tools.rules.insert(key.into(), Access::Ask);
    }
    g.tools.mcp = "http://127.0.0.1:65534/mcp".into();
    general::save(&Store::open().unwrap(), &g).unwrap();
    general::search(&g, "", true).unwrap();
    let mut instruction = DEFAULT_INSTRUCTION.replace("{name}", "Альма");
    let tools = configure(&g, codex, false, &mut instruction);
    let mut failures = vec![];
    let project = std::path::PathBuf::from(var("AI_MATE_PROJECT").unwrap());
    assert!(
        project.ends_with("live-overlay"),
        "Use a disposable overlay"
    );
    let cases=[
        ("rates","доллар к рублю"),
        ("play_music","Включи какую-нибудь песню"),
        ("add_note","Добавь заметку «Проверить сборку» через add_note"),
        ("system_stats","Проверь загрузку процессора и оперативной памяти"),
        ("emotion","улыбнись"),
        ("weather","Симферополь"),
        ("calculate,clock,rates","Используй три инструмента: посчитай (137+12)*17 калькулятором, проверь время в Токио и курс USD/EUR. Кратко."),
        ("search_web","Найди через веб-поиск официальный сайт языка Rust. Дай ссылку."),
        ("read_page","Прочитай страницу https://example.org/ и назови заголовок."),
        ("animation","Запусти один раз анимацию animations/idle/Nostalgia.fbx через инструмент animation."),
        ("find_files,read_file","Найди mint.txt через поиск файлов, затем прочитай его и назови тестовый код."),
        ("timer,remind","Поставь таймер на 60 секунд и напоминание на 1 мая 2030 в 12:00 по местному времени с текстом «Тест»."),
        ("recall","Вызови инструмент поиска в памяти по теме «мята»."),
        ("launch","Открой Блокнот через инструмент запуска программ."),
        ("screen","Сделай снимок экрана через инструмент."),
        ("media","Узнай статус воспроизведения через инструмент плеера."),
        ("computer","Нажми клавишу Tab с помощью инструмента мыши и клавиатуры."),
        ("mcp","Получи список инструментов локального MCP-сервера через доступный инструмент."),
    ];
    for (expected, text) in cases {
        if var("AI_MATE_LIVE_ONLY")
            .is_ok_and(|v| !v.split(',').any(|k| expected.split(',').any(|s| s == k)))
        {
            continue;
        }
        let mut proc = Command::new(var("AI_MATE_LIVE_EXE").unwrap())
            .arg("--core")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let req = Request::Converse {
            tools: tools.clone(),
            target: target.clone(),
            instruction: instruction.clone(),
            memory: String::new(),
            files: vec![],
            image: None,
            chat: 0,
            text: text.into(),
            history: if expected == "weather" {
                vec![(
                    "Какая погода завтра?".into(),
                    "В каком городе проверить прогноз?".into(),
                )]
            } else {
                vec![]
            },
        };
        let deltas = Channel::new(|body| {
            let tauri::ipc::InvokeResponseBody::Json(raw) = body else {
                panic!("expected JSON")
            };
            match serde_json::from_str::<Reply>(&raw).unwrap() {
                Reply::Activity { text } => {
                    let a: Activity = serde_json::from_str(&text).unwrap();
                    if a.status == "ask" {
                        tool_decision(Input {
                            arg: a.id,
                            op: "deny".into(),
                            ..Default::default()
                        })
                        .unwrap();
                    }
                }
                Reply::Schedule { text } => {
                    let (id, at, label): (String, i64, Option<String>) =
                        serde_json::from_str(&text).unwrap();
                    println!("fixture schedule {at} {label:?}");
                    tool_decision(Input {
                        arg: id,
                        op: "allow".into(),
                        ..Default::default()
                    })
                    .unwrap();
                }
                _ => {}
            }
            Ok(())
        });
        let dispatch = |reply| deltas.send(reply).map_err(err);
        let mut runtime = assistant_tools::runtime(&dispatch, &req, g.tools.mode);
        let mut stdin = proc.stdin.take().unwrap();
        writeln!(stdin, "{}", serde_json::to_string(&req).unwrap()).unwrap();
        let mut called = vec![];
        let mut answered = false;
        println!("CASE {provider} {expected}");
        for line in BufReader::new(proc.stdout.take().unwrap()).lines() {
            match serde_json::from_str::<Reply>(&line.unwrap()).unwrap() {
                Reply::ToolCall { name, arguments } => {
                    println!("CALL {name} {arguments}");
                    if name == "animation"
                        && !matches!(
                            arguments["clip"].as_str(),
                            Some("animations/idle/Nostalgia.fbx" | "list")
                        )
                    {
                        panic!("Unexpected clip");
                    }
                    if matches!(name.as_str(), "emotion" | "animation") {
                        workspace::scene(avatar::Command::Refresh, "").unwrap();
                        if name == "emotion" {
                            fs::write(root.join("face-now"), "").unwrap();
                        }
                    }
                    // Never execute unrequested side effects, even with a malformed test configuration.
                    if matches!(
                        name.as_str(),
                        "screen"
                            | "computer"
                            | "launch"
                            | "media"
                            | "mcp"
                            | "play_music"
                            | "add_note"
                    ) {
                        assert_eq!(
                            CATALOG
                                .iter()
                                .find(|t| t.key == name)
                                .unwrap()
                                .decision(&g.tools),
                            Access::Ask
                        );
                    }
                    let out = runtime.execute(&name, &arguments);
                    println!(
                        "RESULT {} {}",
                        out.success,
                        out.text.chars().take(185).collect::<String>()
                    );
                    if name == "read_file" && out.success {
                        assert!(out.text.contains("MINT-724"));
                    }
                    if name == "weather" && out.success {
                        assert!(out.text.contains("tomorrow"));
                    }
                    if name == "calculate" && out.success {
                        assert_eq!(out.text, "2533");
                    }
                    if (out.success && !(name == "animation" && arguments["clip"] == "list"))
                        || out.text == "Отклонено"
                    {
                        called.push(name);
                    }
                    writeln!(stdin, "{}", json!(out)).unwrap();
                }
                Reply::Activity { text } => {
                    let a: Activity = serde_json::from_str(&text).unwrap();
                    println!("NATIVE {} {} {}", a.title, a.status, a.detail);
                    if a.status == "done" {
                        called.push(
                            if a.title == "Веб-поиск" {
                                "search_web"
                            } else {
                                "read_page"
                            }
                            .to_owned(),
                        )
                    }
                }
                Reply::Answer { answer, .. } => {
                    println!(
                        "ANSWER {}",
                        runtime
                            .checked_answer(&answer)
                            .chars()
                            .take(350)
                            .collect::<String>()
                    );
                    answered = true;
                    break;
                }
                Reply::Error { message } => {
                    println!("ERROR {message}");
                    break;
                }
                _ => {}
            }
        }
        drop(stdin);
        proc.wait().unwrap();
        if !answered
            || !expected
                .split(',')
                .all(|name| called.iter().any(|key| key == name))
        {
            failures.push(expected)
        }
    }
    assert!(failures.is_empty(), "Missing results: {failures:?}");
}
