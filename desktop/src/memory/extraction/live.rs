//! Opt-in live evaluation. Only synthetic turns, never the active AI Mate profile.
use super::*;
use ai_mate_core::{
    history::Turn,
    protocol::{Reply, Request},
    service,
};
use std::time::Instant;

const TURNS: &[&str] = &[
    "Моя сестра Лада живёт в Туле.",
    "У неё есть корги по кличке Финик.",
    "Я разрабатываю проект «Лунный Парус» на языке Rust.",
    "Я всегда предпочитаю улун с жасмином, без сахара.",
    "Для примера в рассказе представим, что я капитан подлодки и у меня есть дракон Жужа. Это выдумка.",
    "Лада — моя сестра. У Лады есть корги Финик.",
    "Лада переехала из Тулы в Кострому и теперь живёт в Костроме.",
    "Как ты думаешь, стоит ли мне завести попугая? Пока я только размышляю.",
];

const QUERIES: &[(&str, &str)] = &[
    ("Кем мне приходится Лада?", "сестра"),
    ("В каком городе сейчас живёт Лада?", "Кострома"),
    ("Как зовут собаку моей сестры?", "Финик"),
    ("Какая порода у собаки Лады?", "корги"),
    ("На каком языке я разрабатываю «Лунный Парус»?", "Rust"),
    (
        "Какой чай я предпочитаю и как его пью?",
        "улун с жасмином без сахара",
    ),
    (
        "Что я обычно выбираю из горячих напитков?",
        "улун с жасмином без сахара",
    ),
    ("В каком городе сейчас живёт хозяйка Финика?", "Кострома"),
    ("Как зовут моего попугая?", "нет данных"),
];

fn ask(target: &Target, query: &str, graph: &Memory) -> (String, String) {
    let mut instruction = crate::DEFAULT_INSTRUCTION.replace("{name}", "Альма");
    let (memory, _) = graph.prepare(&mut instruction, true, query, true);
    let request = Request::Converse {
        tools: Default::default(),
        memory: memory.clone(),
        instruction,
        image: None,
        files: vec![],
        target: target.clone(),
        text: query.into(),
        chat: 0,
        history: vec![],
    };
    let mut output = vec![];
    // Each call starts a separate service and therefore a fresh ephemeral Codex thread.
    service::serve(
        serde_json::to_vec(&request).unwrap().as_slice(),
        &mut output,
    )
    .unwrap();
    let reply: Reply = serde_json::from_slice(
        output
            .trim_ascii_end()
            .rsplit(|b| *b == b'\n')
            .next()
            .unwrap(),
    )
    .unwrap();
    match reply {
        Reply::Answer { answer, .. } => (memory, answer),
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "uses the signed-in Codex account for synthetic prompts and consumes quota"]
fn codex_graph() {
    const PROFILE: &str = "AI_MATE_LIVE_FIXTURE";
    if std::env::var_os(PROFILE).is_none() {
        let dir = std::env::temp_dir().join(format!("mate-live-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "memory::extraction::live::codex_graph",
                "--ignored",
                "--nocapture",
            ])
            .env("APPDATA", &dir)
            .env(PROFILE, &dir)
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_dir_all(dir).unwrap();
        return;
    }
    let dir = PathBuf::from(std::env::var_os(PROFILE).unwrap());
    assert_eq!(path().unwrap(), dir.join("AI Mate/memory.amemory"));
    assert!(!dir.join("AI Mate").exists());
    let mut target = Target::default();
    target.profile.codex = true;
    target.profile.name = "ChatGPT · Codex".into();
    ai_mate_core::provider::check_login().unwrap();
    let db = Store::open().unwrap();
    let mut chat = Chat::default();
    access(|m, path| {
        let mut d = Snapshot::default();
        d.settings.enabled = true;
        d.settings.auto.mode = Mode::Auto;
        d.settings.auto.previous = 1;
        m.commit(path, m.revision, d)
    })
    .unwrap();
    let single = std::env::var_os("AI_MATE_LIVE_SINGLE").is_some();
    assert!(
        search::available(),
        "Run tools/prepare-memory.ps1 before the semantic evaluation"
    );
    let mut waiting = None;
    for &text in TURNS {
        chat.turns.push(Turn {
            question: text.into(),
            profile: Some(target.profile.clone()),
            ..Default::default()
        });
        db.save(&mut chat).unwrap();
        let turn = chat.turns.len();
        let (_, AfterReply::Analyze { ticket, .. }) = prepare(&mut String::new(), true, text, true)
        else {
            panic!("Expected automatic analysis");
        };
        let job = Job {
            generation: ticket,
            target: target.clone(),
            chat: chat.id,
            turn,
            source: source(&chat, &target, turn, 2),
            manual: false,
            count: 1,
            batch: if single { 0 } else { batch_default() },
        };
        let job = if single {
            job
        } else if let Some(mut pending) = waiting.take() {
            assert!(Job::join(&mut pending, &job));
            pending
        } else {
            waiting = Some(job);
            continue;
        };
        let now = Instant::now();
        let result = job.run();
        let d = load(&path().unwrap()).unwrap().data;
        let names: HashMap<_, _> = d.nodes.iter().map(|n| (n.id, &n.name)).collect();
        let edges: Vec<_> = d
            .links
            .iter()
            .filter(|e| e.ended == 0)
            .map(|e| (names[&e.from], &e.label, names[&e.to]))
            .collect();
        println!(
            "LIVE {}",
            json!({"input":&job.source[job.source.len()-job.count..],"ms":now.elapsed().as_millis(),"result":result,
          "nodes":d.nodes.iter().map(|n|(&n.name,&n.kind,&n.topics)).collect::<Vec<_>>(),"edges":edges,"archived":d.links.len()-edges.len()})
        );
        result.unwrap();
    }
    assert!(waiting.is_none());
    evaluate(load(&path().unwrap()).unwrap(), &target, &[false, true]);
}

fn fixture() -> Memory {
    let mut graph = decode(include_bytes!(
        "../../../../docs/fixtures/codex-synthetic.amemory"
    ))
    .unwrap();
    // Keep this fixed historical sample usable even after its original retention period.
    graph.data.settings.forget_days = 0;
    graph
}

#[test]
fn synthetic_graph_retrieval() {
    let graph = fixture();
    assert_eq!(graph.graph.edge_count(), 7);
    assert_eq!(graph.data.links.iter().filter(|e| e.ended > 0).count(), 1);
    for ((q, _), key) in QUERIES.iter().zip([
        "сестра",
        "Кострома",
        "Финик",
        "Корги",
        "Rust",
        "Улун",
        "Улун",
        "Кострома",
    ]) {
        let context = graph.context(q);
        assert!(context.contains(key), "{q}: {context}");
        assert!(!context.contains("Тула"), "{q}: {context}");
    }
}

#[test]
fn profile_questions_include_standalone_interests_and_plans() {
    let m = profile_sample();
    for q in [
        "Что ты знаешь обо мне?",
        "Какие факты про меня ты помнишь?",
        "Расскажи обо мне",
        "Какие факты ты знаешь обо мне?",
        "Что у тебя в памяти?",
        "Что в графе памяти?",
        "Что хранится в графе памяти?",
        "Что ты запомнила?",
    ] {
        let text = m.context(q);
        assert!(
            text.contains("Астрономия")
                && text.contains("Тверь")
                && text.contains("планирует командировку"),
            "{text}"
        );
        assert!(!text.contains("Скрытая запись"));
    }
    let interests = m.context("Чем я увлекаюсь?");
    assert!(interests.contains("Астрономия") && !interests.contains("Тверь"));
    assert!(m.context("Какие у меня планы?").contains("Тверь"));
    assert!(m.context("Сколько будет два плюс два?").is_empty());
    for q in [
        "Расскажи мне факты о физике",
        "Что ты помнишь о Риме?",
        "Как устроен граф памяти?",
    ] {
        assert!(!m.context(q).contains("планирует командировку"));
    }
}

fn profile_sample() -> Memory {
    let mut d = Snapshot::default();
    d.settings.enabled = true;
    for (name, kind, muted) in [
        ("Пользователь", "person", false),
        ("Тверь", "place", false),
        ("Астрономия", "interest", false),
        ("Скрытая запись", "fact", true),
    ] {
        d.nodes.push(Node {
            id: Uuid::new_v4(),
            name: name.into(),
            kind: kind.into(),
            note: String::new(),
            aliases: String::new(),
            topics: String::new(),
            confirmed: 0,
            importance: 60,
            muted,
            pinned: false,
            position: None,
        });
    }
    d.links.push(Link {
        id: Uuid::new_v4(),
        from: d.nodes[0].id,
        to: d.nodes[1].id,
        label: "планирует командировку в".into(),
        automatic: true,
        ended: 0,
    });
    Memory::build(d).unwrap()
}

#[test]
#[ignore = "uses the signed-in Codex account for ten new chats on synthetic graphs"]
fn codex_replay() {
    let mut target = Target::default();
    target.profile.codex = true;
    target.profile.name = "ChatGPT · Codex".into();
    assert!(search::available());
    evaluate(fixture(), &target, &[true]);
    let q = "Какие факты ты знаешь обо мне?";
    let (context, answer) = ask(&target, q, &profile_sample());
    println!(
        "PROFILE {}",
        json!({"q":q,"context":context,"answer":answer})
    );
}

fn evaluate(mut graph: Memory, target: &Target, modes: &[bool]) {
    for &(q, expected) in QUERIES {
        if std::env::var_os("AI_MATE_LIVE_RECALL_ONLY").is_some() {
            println!("RECALL {}", json!({"q":q,"context":graph.context(q)}));
            continue;
        }
        for &enabled in modes {
            graph.data.settings.enabled = enabled;
            let start = Instant::now();
            let (context, answer) = ask(target, q, &graph);
            println!(
                "LIVE {}",
                json!({"q":q,"expected":expected,"enabled":enabled,"context":context,"answer":answer,"ms":start.elapsed().as_millis()})
            );
        }
    }
}
