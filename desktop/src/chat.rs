use super::*;
pub(super) fn page(db: &Store, c: Chat) -> Result<Page> {
    Ok(Page {
        approval_mode: db.approval_mode(c.id).map_err(err)?,
        actions: c.turns.iter().map(|t| t.actions.clone()).collect(),
        memory_notice: None,
        chats: db.list().map_err(err)?,
        id: c.id,
        draft: c.draft,
        usage: c.turns.iter().map(|t| t.usage).collect(),
        generated: c.turns.iter().map(|t| t.generated.clone()).collect(),
        previews: c.turns.iter().map(|t| t.previews.clone()).collect(),
        models: c
            .turns
            .iter()
            .map(|t| t.profile.as_ref().map(|p| p.model.clone()))
            .collect(),
        reasoning: c
            .turns
            .iter()
            .map(|t| Reasoning {
                text: {
                    let (inline, _) = provider::split_thought(&t.answer);
                    if t.reasoning.is_empty() {
                        inline.to_owned()
                    } else {
                        t.reasoning.clone()
                    }
                },
                ms: t.reasoning_ms,
                summary: t.profile.as_ref().is_some_and(|p| p.codex),
            })
            .collect(),
        turns: c
            .turns
            .into_iter()
            .map(|t| {
                (
                    t.display.unwrap_or(t.question),
                    provider::split_thought(&t.answer).1.to_owned(),
                )
            })
            .collect(),
    })
}
#[tauri::command]
pub async fn open_chat(id: i64) -> Result<Page> {
    tts::stop();
    let db = Store::open()?;
    let c = if id == 0 {
        Chat::default()
    } else {
        db.load(id)?
    };
    page(&db, c)
}
pub(super) fn personality(db: &Store) -> Result<(String, String)> {
    let (name, template) = db
        .companion()
        .map_err(err)?
        .unwrap_or_else(|| ("Альма".into(), DEFAULT_INSTRUCTION.into()));
    let template = companion_template(&template, &name);
    Ok((name, template))
}

fn companion_template(text: &str, name: &str) -> String {
    let template = name_template(text, name);
    let legacy = DEFAULT_INSTRUCTION.replace(
        "Используй доступные инструменты по делу. Сообщай только о подтверждённых действиях.",
        "Не вызывай инструменты и не приписывай себе действий за пределами чата.",
    );
    if template.replace("\r\n","\n").trim()==legacy || template.replace("\r\n", "\n").trim() == "Тебя зовут {name}.\nОтвечай на языке пользователя. Только текст, без инструментов и файлов." {
        return DEFAULT_INSTRUCTION.into();
    }
    template
}

pub(super) fn name_template(text: &str, name: &str) -> String {
    if name.is_empty() || name == "{name}" {
        return text.into();
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    text.split("{name}")
        .map(|part| {
            let mut out = String::new();
            let mut last = 0;
            for (start, _) in part.match_indices(name) {
                let end = start + name.len();
                if part[..start].chars().next_back().is_some_and(word)
                    || part[end..].chars().next().is_some_and(word)
                {
                    continue;
                }
                out.push_str(&part[last..start]);
                out.push_str("{name}");
                last = end;
            }
            out.push_str(&part[last..]);
            out
        })
        .collect::<Vec<_>>()
        .join("{name}")
}

pub(super) fn instruction(db: &Store) -> Result<String> {
    let (name, template) = personality(db)?;
    let prefix = if template.starts_with("Тебя зовут {name}.") {
        ""
    } else {
        "Тебя зовут {name}.\n"
    };
    Ok(format!("{prefix}{template}\nФото отправляй как ![описание](прямая HTTPS-ссылка на изображение). Не выдумывай ссылки.").replace("{name}", &name))
}

#[test]
fn personality_uses_name_tokens() {
    assert_eq!(companion_template("Тебя зовут Луна.\r\nОтвечай на языке пользователя. Только текст, без инструментов и файлов.", "Луна"), DEFAULT_INSTRUCTION);
    assert_eq!(
        companion_template("Говори кратко.", "Луна"),
        "Говори кратко."
    );
    assert_eq!(
        name_template("Альма, {name}, Альманах", "Альма"),
        "{name}, {name}, Альманах"
    );
    assert_eq!(name_template("{name}", "name"), "{name}");
}

fn thumbnail(url: &str) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if url.starts_with("data:text/plain;base64,") {
        return Some(url.to_owned());
    }
    if !url.starts_with("data:image/") {
        return None;
    }
    let bytes = STANDARD.decode(url.split_once(',')?.1).ok()?;
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let img = reader.decode().ok()?.thumbnail(1600, 1600).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84)
        .encode_image(&img)
        .ok()?;
    Some(format!("data:image/jpeg;base64,{}", STANDARD.encode(out)))
}
fn converse(
    db: &Store,
    target: Target,
    input: Input,
    deltas: tauri::ipc::Channel<protocol::Reply>,
) -> Result<Page> {
    let mut target = target;
    if input.arg == "fallback" && !target.profile.fallback.is_empty() {
        target.profile.model = target.profile.fallback.clone();
    }
    let Input {
        id,
        mut text,
        cut,
        files,
        ..
    } = input;
    let original = text.clone();
    use base64::Engine;
    let mut general = general::read(db);
    let mode = db.approval_mode(id).map_err(err)?;
    if mode != input.approval_mode {
        return Err("Режим доступа изменился. Откройте чат заново.".into());
    }
    general.tools.mode = mode;
    if general.block_files && !files.is_empty() {
        return Err("Вложения отключены".into());
    }
    let display = (!files.is_empty()).then(|| original.clone());
    let mut previews = files;
    let mut outgoing = Vec::new();
    let mut history_text = original.clone();
    let local = target.local();
    for (name, url) in &previews {
        let marker = format!("\n[Вложение: {name}]");
        if let Some(data) = url.strip_prefix("data:text/plain;base64,") {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(err)?;
            let contents = format!("\n{name}\n{}", String::from_utf8_lossy(&bytes));
            history_text.push_str(&contents);
            if !local {
                text.push_str(&contents);
                continue;
            }
        } else {
            history_text.push_str(&marker);
        }
        text.push_str(&marker);
        outgoing.push((name.clone(), url.clone()));
    }
    let files = outgoing;
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("Введите сообщение".into());
    }
    let mut c = if id == 0 {
        Chat::default()
    } else {
        db.load(id)?
    };
    let context = if general.no_context {
        vec![]
    } else {
        c.context(&target.profile, cut.filter(|&n| n < c.turns.len()))
    };
    let mut instruction = instruction(db)?;
    let (memory, after_reply) = if target.profile.is_secret() {
        (String::new(), memory::AfterReply::None)
    } else {
        memory::prepare(
            &mut instruction,
            &mut general,
            &original,
            cut.is_none() && input.arg != "fallback",
        )
    };
    let start = Instant::now();
    let tools = assistant_tools::configure(
        &general,
        target.profile.codex,
        input.without_tools || target.profile.is_secret(),
        &mut instruction,
    );
    let (answer, usage, reasoning, actions, generated) = exchange::ask(
        protocol::Request::Converse {
            tools,
            memory,
            target: target.clone(),
            chat: id,
            text,
            history: context,
            instruction,
            files,
            image: None,
        },
        deltas,
        general.voice,
        mode,
    )?;
    if id != 0 {
        let latest = db.load(id)?;
        if serde_json::to_value(&latest.turns).map_err(err)?
            != serde_json::to_value(&c.turns).map_err(err)?
        {
            return Err("Диалог изменён в другом окне. Откройте его заново.".into());
        }
        c = latest;
    }
    if c.draft.trim() == original.trim() || cut.is_none() {
        c.draft.clear()
    }
    if let Some(n) = cut {
        c.turns.truncate(n);
    }
    if db.preferences().2 {
        avatar::bubble(&answer);
    }
    let elapsed_ms = start.elapsed().as_millis() as u64;
    for (_, url) in &mut previews {
        *url = thumbnail(url).unwrap_or_default()
    }
    let used_emotion = actions.iter().any(|a| a.key == "emotion");
    c.turns.push(history::Turn {
        actions,
        previews,
        display,
        generated,
        question: history_text.trim().to_owned(),
        answer,
        reasoning: reasoning.text,
        reasoning_ms: reasoning.ms,
        profile: Some(target.profile.clone()),
        elapsed_ms,
        usage,
        ..Default::default()
    });
    db.save(&mut c).map_err(err)?;
    let memory_notice = modules::ReplySaved {
        chat: &c,
        target,
        history: !general.no_context,
        smile: !used_emotion && db.smile().unwrap_or(false),
    }
    .dispatch(after_reply);
    let mut result = page(db, c)?;
    result.memory_notice = memory_notice;
    Ok(result)
}
#[tauri::command]
pub async fn send_message(
    input: Input,
    deltas: tauri::ipc::Channel<protocol::Reply>,
    state: tauri::State<'_, Active>,
) -> Result<Page> {
    let target = state
        .lock()
        .map_err(err)?
        .clone()
        .ok_or("Выберите подключение")?;
    tauri::async_runtime::spawn_blocking(move || converse(&Store::open()?, target, input, deltas))
        .await
        .map_err(err)?
}
