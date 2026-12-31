use super::*;
use base64::Engine;
use pulldown_cmark::{html, Event, Parser, Tag, TagEnd};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = window, js_name = sendChat)]
    async fn send_chat(input: JsValue, on_delta: &js_sys::Function) -> Result<JsValue, JsValue>;
}

async fn stream_answer(input: Input, emit: impl FnMut(String, String) + 'static) -> Result<Page, String> {
    let input = serde_wasm_bindgen::to_value(&input).map_err(|e| e.to_string())?;
    let callback = Closure::wrap(Box::new(emit) as Box<dyn FnMut(String, String)>);
    let data = send_chat(input, callback.as_ref().unchecked_ref())
        .await
        .map_err(|e| e.as_string().unwrap_or("Ошибка связи".into()))?;
    serde_wasm_bindgen::from_value(data).map_err(|e| e.to_string())
}
fn markdown(s: &str) -> String {
    let mut out = String::new();
    let mut link=false;
    let mut image=false;
    html::push_html(
        &mut out,
        Parser::new(s).filter_map(|e| match e {
            Event::Html(t) | Event::InlineHtml(t) => Some(Event::Text(t)),
            Event::Start(tag @ Tag::Link { .. })=>{
                link=matches!(&tag,Tag::Link{dest_url,..} if dest_url.starts_with("https://"));
                link.then_some(Event::Start(tag))
            }
            Event::End(TagEnd::Link)=>std::mem::take(&mut link).then_some(Event::End(TagEnd::Link)),
            Event::Start(tag @ Tag::Image { .. })=>{
                image=matches!(&tag,Tag::Image{dest_url,..} if dest_url.starts_with("https://") ||
                    ["png","jpeg","webp","gif"].iter().any(|mime|dest_url.starts_with(&format!("data:image/{mime};base64,"))));
                image.then_some(Event::Start(tag))
            }
            Event::End(TagEnd::Image)=>std::mem::take(&mut image).then_some(Event::End(TagEnd::Image)),
            other => Some(other),
        }),
    );
    // Keep remote URLs inert until the user chooses to load the photo.
    out.replace("<img src=\"https://", "<img data-photo=\"https://")
        .replace("<img ", "<img loading=\"lazy\" decoding=\"async\" referrerpolicy=\"no-referrer\" ")
}
type Files = Vec<(String, String)>;
fn attach(u: Ui, files: Sig<Files>, list: web_sys::FileList) {
    if u.prefs.get_untracked().general.block_files {notify("Вложения отключены в настройках ИИ".into());return}
    // FileList is live and becomes empty after clearing the picker or returning from drop.
    let picked: Vec<_> = (0..list.length()).filter_map(|i| list.get(i)).collect();
    let id = u.page.with_untracked(|p| p.id);
    spawn_local(async move {
        for f in picked {
            if f.size() > 20. * 1024. * 1024. {
                notify("Лимит вложений — 20 МБ".into());
                break;
            }
            let Ok(buf) = wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await else {
                notify("Не удалось прочитать файл".into());
                continue;
            };
            if u.busy.get_untracked() || id != u.page.with_untracked(|p| p.id) {
                return;
            }
            let bytes = js_sys::Uint8Array::new(&buf).to_vec();
            let plain = bytes.len() <= 1024 * 1024
                && !bytes.contains(&0)
                && std::str::from_utf8(&bytes).is_ok();
            let mime = match f.type_().as_str() {
                "image/png" => "image/png",
                "image/jpeg" => "image/jpeg",
                "image/webp" => "image/webp",
                "image/gif" => "image/gif",
                "application/pdf" => "application/pdf",
                _ if plain => "text/plain",
                _ => "application/octet-stream",
            };
            let url = format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            );
            if files.with_untracked(|v| v.iter().map(|t| t.1.len()).sum::<usize>()) + url.len()
                > 20 * 1024 * 1024 * 4 / 3 + 64
            {
                notify("Лимит вложений — 20 МБ".into());
                break;
            }
            files.update(|v| v.push((f.name(), url)));
        }
    })
}
fn activity(ms: i64) -> String {
    match ms.max(0) / 60_000 {
        0 => "только что".into(),
        m @ 1..=59 => format!("{m} мин. назад"),
        m @ 60..=1439 => format!("{} ч. назад", m / 60),
        m => format!("{} дн. назад", m / 1440),
    }
}

#[component]
pub fn Chat() -> impl IntoView {
    let u = ui();
    let Ui {
        tab,
        chats,
        page,
        draft,
        prefs,
        busy,
        pending,
        options,
        ..
    } = u;
    let history = RwSignal::new(match local("chatHistoryOpen").as_str() {
        "1" => true,
        "0" => false,
        _ => u.wide.get_untracked(),
    });
    let query = sig::<String>();
    let now = RwSignal::new(js_sys::Date::now() as i64);
    set_interval(move || now.set(js_sys::Date::now() as i64), Duration::from_secs(30));
    let cut = sig::<Option<usize>>();
    let partial = sig::<String>();
    let thoughts = sig::<String>();
    let tool_events=sig::<Vec<Activity>>();
    let off=sig::<bool>();
    let files = sig::<Files>();
    let bottom = NodeRef::<leptos::html::Div>::new();
    let editor = NodeRef::<leptos::html::Textarea>::new();
    let focus = move || {
        request_animation_frame(move || {
            if let Some(el) = editor.get_untracked() {
                let _ = el.focus();
            }
            if let Some(el) = bottom.get_untracked() {
                el.scroll_into_view()
            }
        })
    };
    let welcome = Memo::new(move |_| !pending.get() && page.with(|p| p.turns.is_empty()));
    Effect::new(move |_| {
        if tab.get() == 0 && u.model_changed.get().is_some() {
            request_animation_frame(move || {
                if let Some(el) = bottom.get_untracked() {
                    el.scroll_into_view()
                }
            });
        }
    });
    let greeting = RwSignal::new(next_greeting());
    let show_page = move |p: Page| {
        u.model_changed.set(None);
        draft.set(p.draft.clone());
        files.set(vec![]);
        cut.set(None);
        u.set_page(p);
        focus();
    };
    let edit = move |id: i64, name: String, action: &'static str| {
            spawn_local(async move {
                let result = if action == "delete" {
                    mate_dialog(&format!("Удалить чат «{name}»?"), "", action).await
                } else {
                    mate_dialog("Название чата", &name, action).await
                };
                let Some(text) = result.as_string() else { return };
                if busy.get_untracked() || (action == "rename" && text == name) {
                    return;
                }
                busy.set(true);
                match work(Input { id, text, ..op(action) }).await {
                    Ok(list) if action == "delete" && page.with_untracked(|p| p.id == id) => {
                        greeting.set(next_greeting());
                        show_page(Page { chats: list, ..Default::default() });
                    }
                    Ok(list) => chats.set(list),
                    Err(e) => notify(e),
                }
                busy.set(false);
            });
    };
    let load = move |id: i64, action: &'static str, text: String| {
        if busy.get_untracked() {
            return;
        }
        let send = matches!(action, "send" | "retry");
        if send && text.trim().is_empty() && files.with_untracked(Vec::is_empty) {
            return;
        }
        busy.set(true);

        pending.set(send);
        if send {
            tool_events.set(vec![]);
            partial.set(String::new());
            thoughts.set(String::new());
            focus()
        }
        let outgoing=if send {files.get_untracked()}else{vec![]};
        let input = Input {
            id,
            text,
            arg: if action == "retry" {
                "fallback".into()
            } else {
                String::new()
            },
            cut: cut.get_untracked(),
            files: outgoing,
            without_tools:off.get_untracked(),
            approval_mode:u.approval_mode.get_untracked(),
            ..op(action)
        };
        spawn_local(async move {
            let result: Result<Page, String> = match action {
                "send" | "retry" => stream_answer(input, move |kind, delta| {
                    if kind=="schedule"{
                        if let Ok(item)=serde_json::from_str::<(String,BoardAction)>(&delta){u.board_action.set(Some(item));return}
                        if let Ok(item)=serde_json::from_str(&delta){u.schedule.set(Some(item))}
                        return;
                    }
                    if kind=="activity"{
                        if let Ok(a)=serde_json::from_str::<Activity>(&delta){
                            if a.status=="ask"{u.approval.set(Some(a.clone()))}
                            else if u.approval.with_untracked(|v|v.as_ref().is_some_and(|old|old.id==a.id)){u.approval.set(None)}
                            tool_events.update(|v|{
                                if let Some(old)=v.iter_mut().find(|old|old.id==a.id){*old=a}else{v.push(a)}
                            });
                            request_animation_frame(move||if let Some(el)=bottom.get_untracked(){el.scroll_into_view()});
                        }
                        return;
                    }
                    if kind == "reasoning" {
                        thoughts.update(|s| s.push_str(&delta));
                        return;
                    }
                    partial.update(|s| s.push_str(&delta));
                    request_animation_frame(move || {
                        if let Some(el) = bottom.get_untracked() {
                            el.scroll_into_view()
                        }
                    });
                }).await,
                "open" => {
                    async {
                        let (old, changed) =
                            page.with_untracked(|p| (p.id, p.draft != draft.get_untracked()));
                        if changed && cut.get_untracked().is_none() {
                            let _: Page = work(Input {
                                id: old,
                                text: draft.get_untracked(),
                                ..op("draft")
                            })
                            .await?;
                        }
                        call("open_chat", input).await
                    }
                    .await
                }
                _ => work(input).await,
            };
            match result {
                Ok(p) => {
                    if let Some(message) = &p.memory_notice {
                        notify(message.clone());
                        if let Ok(event) = web_sys::Event::new("memory-changed") {
                            let _ = window().dispatch_event(&event);
                        }
                    }
                    show_page(p)
                }
                Err(e) => notify(e),
            }
            busy.set(false);
            u.approval.set(None);
            pending.set(false);
        });
    };
    let submit = move || load(page.with_untracked(|p| p.id), "send", draft.get_untracked());
    let show_history = move |_| {
        let open = !history.get_untracked();
        history.set(open);
        remember("chatHistoryOpen", if open { "1" } else { "0" });
    };
    let sidebar_icon = || view! {
        <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
            <rect x="2" y="3" width="16" height="14" rx="3"/><path d="M8 3v14"/>
        </svg>
    };
    let catalog = sig::<Vec<(String, Vec<String>)>>();
    let fetching = sig::<bool>();
    let request = sig::<usize>();
    let load_models = move || {
        request.update(|n| *n += 1);
        let current = request.get_untracked();
        let config = options.get_untracked().active;
        if config.name.is_empty() {
            return;
        }
        fetching.set(true);
        spawn_local(async move {
            let result = call::<Vec<(String, Vec<String>)>>(
                "models",
                Input {
                    config: config.clone(),
                    ..Default::default()
                },
            )
            .await;
            if request.get_untracked() != current { return }
            if options
                .with_untracked(|o| o.active.name == config.name && o.active.url == config.url)
            {
                match result {
                    Ok(v) => {
                        if v.is_empty() {
                            notify("Каталог пуст. Укажите модель в подключениях.".into())
                        }
                        if u.cfg.with_untracked(|c|c.name==config.name && c.url==config.url){u.models.set(v.clone())}
                        catalog.set(v)
                    }
                    Err(e) => notify(e),
                }
            }
            fetching.set(false);
        })
    };
    Effect::new(move |previous: Option<(String, String, bool)>| {
        let active = options.with(|o| o.active.clone());
        let profile = (active.name.clone(), active.url.clone(), active.codex);
        // A successful sign-in can keep the same profile after a failed startup.
        if previous.as_ref() != Some(&profile)
            || (active.is_alma() && catalog.with_untracked(|v| v.is_empty()))
        {
            catalog.set(vec![]);
            if active.codex || !active.model.is_empty() {
                load_models()
            }
        }
        profile
    });
    let steps = move || options.with(|o| catalog.with(|v| effort_steps(&o.active, v)));
    let select = move |model: bool, value: String| {
        let mut c = options.get_untracked().active;
        if model {
            c.model = value;
            c.effort.clear()
        } else {
            c.effort = value
        }
        u.cfg.set(c);
        u.connect(false)
    };
    let preview = sig::<Option<String>>();
    let effort = move || {
        preview
            .get()
            .unwrap_or_else(|| options.with(|o| o.active.effort.clone()))
    };
    let position = move || {
        steps()
            .iter()
            .position(|v| v == &effort())
            .unwrap_or_default()
    };
    let model = move || options.with(|o| pretty(&o.active.model));
    let new_chat = move |_| {
        greeting.set(next_greeting());
        query.set(String::new());
        load(0, "open", String::new())
    };
    let copy = move |text| u.run(Input { text, ..op("copy") });
    let selected_answer = sig::<String>();
    let choosing_list = sig::<bool>();
    let editing = move || cut.get().is_some();
    view! {
    <div class="chat screen" hidden=move||tab.get()!=0||u.dots.get() class:home=move||welcome.get()
    on:dragover=move|e|e.prevent_default() on:drop=move|e|{e.prevent_default();if let Some(list)=e.data_transfer().and_then(|d|d.files()){attach(u,files,list)}}>
    {reply::menu(selected_answer, choosing_list)}
    <div class="rail" hidden=history>
        <button title="История" aria-label="Открыть историю" on:click=show_history>{sidebar_icon()}</button>
        <button title="Новый чат" aria-label="Новый чат" disabled=busy on:click=new_chat><i>""</i></button>
    </div>
    <aside class="drawer" aria-label="История чатов" class:expanded=history hidden=move||!history.get()>
    <div class="row">
        <strong>"Чаты"</strong>
        <button title="Скрыть историю" aria-label="Скрыть историю" on:click=show_history>{sidebar_icon()}</button>
    </div>
    <button class="new-chat" disabled=busy on:click=new_chat><i>""</i>"Новый чат"</button>
    <label class="chat-search"><i aria-hidden="true">""</i><input type="search" aria-label="Поиск чатов" placeholder="Поиск чатов" prop:value=query on:input=move|e|query.set(event_target_value(&e))/></label>
    <div class="list">{move||{
        let q = query.get().trim().to_lowercase();
        let current = page.with(|p| p.id);
        let rows = chats.with(|list| list.iter()
            .filter(|(_,name,..)| name.to_lowercase().contains(&q))
            .map(|&(id,ref name,touched,count)| {
                let title = name.clone();
                view! {
                    <div class="chat-row" class:active=id==current>
                        <button disabled=busy title=name.clone() aria-current=(id==current).then_some("true") on:click=move |_|load(id,"open",String::new())>
                            <strong>{name.clone()}</strong>
                            <small>{move||activity(now.get()-touched)}<span title="Сообщений"><i aria-hidden="true">""</i>{count}</span></small>
                        </button>
                        <button class="remove" title="Удалить" aria-label="Удалить чат" disabled=busy on:click=move |_|edit(id,title.clone(),"delete")><i>""</i></button>
                    </div>
                }
            }).collect_view());
        view! {<small hidden=!rows.is_empty()>{if q.is_empty(){"Здесь появятся ваши чаты"}else{"Ничего не найдено"}}</small>{rows}}
    }}</div>
    </aside>
    <div class="conversation">
    <div class="hello" hidden=move||!welcome.get()><h1>"твоя "{move||prefs.with(|p|p.name.clone())}</h1><div>{greeting}</div></div>
    {move||welcome.get().then(||u.model_changed.get().map(model_notice))}
    <div class="row topic">{move||{
        let id = page.with(|p| p.id);
        chats.with(|list| list.iter().find(|c| c.0 == id).map(|(_,name,..)| {
            let title = name.clone();
            view! {<button title="Переименовать чат" aria-label="Переименовать чат" disabled=busy on:click=move |_|edit(id,title.clone(),"rename")><strong>{name.clone()}</strong></button>}
        }))
    }}</div>
    <div class="thread" hidden=move||welcome.get() style:font-size=move||format!("{}px",16+prefs.with(|p|p.scale.clamp(-3,8)))>
    {move||page.with(|p|p.turns.iter().cloned().enumerate().map(|(n,(q,a))|{
    let mut thumbs=p.previews.get(n).cloned().unwrap_or_default();
    let mut q=q;
    if thumbs.is_empty(){
        while let Some((body,tag))=q.rsplit_once("\n[Вложение: "){
            let Some(name)=tag.strip_suffix(']') else{break};
            thumbs.insert(0,(name.into(),String::new()));q=body.to_owned();
        }
    }
    let q1=q.clone();let q2=q.clone();let answer=markdown(&a);
    let last=n+1==p.turns.len();
    let changed = n.checked_sub(1).and_then(|i| {
        let from = p.models.get(i)?.as_ref()?;
        let to = p.models.get(n)?.as_ref()?;
        (from != to).then(|| model_notice(to.clone()))
    });
    let thought = p.reasoning.get(n).filter(|r| !r.text.trim().is_empty()).map(|r| {
        let label = if r.summary { "Краткое изложение рассуждений" } else { "Размышления" };
        let duration = r.ms.map(|ms| format!("Время размышлений — {:.1} с", ms as f64 / 1000.).replace('.', ","));
        let body = markdown(&r.text);
        view! {<details class="thought"><summary title=duration>{label}</summary><div inner_html=body></div></details>}
    });
    view!{
    {changed}
    {sent_files(thumbs)}
    <div class="question glass" hidden=q.is_empty()><span>{q.clone()}</span><button title="Копировать" on:click=move |_|copy(q1.clone())><i>""</i></button>
    <button title="Изменить" disabled=busy on:click=move |_|{cut.set(Some(n));draft.set(q2.clone());focus()}><i>""</i></button></div>
    <div class="reply">
    {thought}
    {tools::log(p.actions.get(n).cloned().unwrap_or_default(),false)}
    {sent_files(p.generated.get(n).into_iter().flatten().map(|url|("Рисунок ИИ".into(),url.clone())).collect())}
    <div class="answer" inner_html=answer></div>
    <div class="answer-actions">
    {let text=a.clone();view!{<button title="Копировать" on:click=move |_|copy(text.clone())>
        {reply::icon("M9 6h9a2 2 0 0 1 2 2v11a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2Z M4 17a2 2 0 0 1-1-2V5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 1")}
    </button>}}
    <button hidden=!last title="Повторить" disabled=busy on:click=move |_|{
        let previous=page.with_untracked(|p|p.previews.get(n).cloned().unwrap_or_default());
        if !files.with_untracked(Vec::is_empty) {
            notify("В черновике уже есть вложения. Отправьте их или уберите перед повтором.".into());
            return;
        }
        cut.set(Some(n));
        draft.set(q.clone());
        if previous.iter().any(|(_,data)|data.is_empty()) {
            notify("Чтобы повторить запрос, прикрепите исходные файлы заново.".into());
            focus();
            return;
        }
        files.set(previous);
        load(page.with_untracked(|p|p.id),"retry",q.clone())
    }>{reply::icon("M20 11a8 8 0 0 0-14-4L4 10m0-4v4h4 M4 13a8 8 0 0 0 14 4l2-3m0 4v-4h-4")}</button>
    {let text=a.clone();view!{<button title="Озвучить" on:click=move |_|u.run(Input{text:text.clone(),prefs:Some(prefs.get_untracked()),..op("voice_read")})>
        {reply::icon("M3 8h4l6-4v16l-6-4H3Z M16 9a5 5 0 0 1 0 6 M19 6a9 9 0 0 1 0 12")}
    </button>}}
    <button class="reply-more" title="Ещё" aria-label="Ещё" popovertarget="reply-menu"
        disabled=move||u.board.get().is_none() on:click=move |_|{selected_answer.set(a.clone());choosing_list.set(false)}>
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" aria-hidden="true">
            <circle cx="8" cy="4" r="1.25"/><circle cx="8" cy="8" r="1.25"/><circle cx="8" cy="12" r="1.25"/>
        </svg>
    </button>
    {p.usage.get(n).copied().filter(|s|s.input_tokens.is_some()||s.total.is_some()).map(|s|reply::usage(s,n))}
    </div></div>
    }}).collect_view())}
    {move||u.model_changed.get().map(model_notice)}
    <div hidden=move||!pending.get()>{move||if pending.get(){sent_files(files.get())}else{().into_any()}}<div class="question glass" hidden=move||draft.with(String::is_empty)>{draft}</div>
    {move||pending.get().then(||view!{
        <details class="thought" hidden=move||thoughts.with(String::is_empty) class:working=move||partial.with(String::is_empty)>
            <summary>{move||if partial.with(String::is_empty){"Думаю…"}else{"Размышления"}}</summary>
            <div class="thought-stream">{thoughts}</div>
        </details>
    })}
    {move||tools::log(tool_events.get(),true)}
    <div class="live">{move||if partial.with(String::is_empty)&&thoughts.with(String::is_empty)&&tool_events.with(Vec::is_empty){"Жду ответ…".into()}else{partial.get()}}</div></div>
    <div node_ref=bottom></div>
    </div>
    <div class="composer">
    <button hidden=move||!editing() on:click=move |_|{cut.set(None);draft.set(page.with_untracked(|p|p.draft.clone()))}>"Отменить замену ветки ×"</button>
    <div class="attachments" hidden=move||pending.get()||files.with(Vec::is_empty)>{move||files.with(|v|v.iter().enumerate().map(|(i,(name,url))|{
    let pic=url.starts_with("data:image/");
    let ext=name.rsplit_once('.').map(|x|x.1.to_uppercase()).unwrap_or("Файл".into());
    let name=name.clone();
    view!{<div class="attachment" data-text=if url.starts_with("data:text/plain;"){url.clone()}else{String::new()} class:picture=pic title=name.clone()>
    {if pic {view!{<img src=url.clone() alt=name.clone()/>}.into_any()}else{view!{<i>""</i><div><strong>{name.clone()}</strong><small>{ext}</small></div>}.into_any()}}
    <button title="Удалить вложение" disabled=busy on:click=move |_|files.update(|v|{v.remove(i);})>"×"</button></div>}
    }).collect_view())}</div>
    <div class="compose-line">
    <textarea node_ref=editor rows="1" disabled=busy placeholder="Поручите что угодно" prop:value=draft
    on:paste=move |e|{if let Some(list)=e.clipboard_data().and_then(|d|d.files()).filter(|v|v.length()>0){e.prevent_default();attach(u,files,list)}}
    on:input=move|e|draft.set(event_target_value(&e)) on:keydown=move|e|{if e.key()=="Enter"&&!e.shift_key()&&!e.is_composing(){e.prevent_default();submit()}}></textarea>
    </div>
    <div class="row controls">
    <label class="plus" title="Добавить файлы"><svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M10 3v14M3 10h14"/></svg>
    <input type="file" multiple hidden disabled=busy on:change=move|e|{let input=event_target::<web_sys::HtmlInputElement>(&e);if let Some(list)=input.files(){attach(u,files,list)}input.set_value("")}/></label>
    {has_module("assistant").then(|| view!{<tools::Quick off=off/>})}
    <details class="thinking"><summary><b title=model>{model}</b><span>{move||effort_label(&effort())}</span></summary>
    <div class="efforts">
    <details class="models"><summary><i>""</i><b title=model>{model}</b><span>{move||effort_label(&effort())}</span>" ›"</summary>
    <div class="choices">
    <button title="Подключения" on:click=move |_|u.ai_settings()>{move||options.with(|o|format!("Подключения · {}",o.active.name))}</button>
    <button disabled=fetching on:click=move |_|load_models()>"Обновить модели"</button>
    {move||{let c=options.get().active;let mut ids=catalog.get().into_iter().map(|m|m.0).collect::<Vec<_>>();
    if c.codex && c.url.is_empty(){ids.insert(0,String::new())}
    ids.into_iter().map(|id|{let label=pretty(&id);view!{<button class:active=id==c.model disabled=busy on:click=move |_|select(true,id.clone())>{label}</button>}}).collect_view()}}
    <hr/>
    {move||steps().into_iter().map(|value|{
    let label=effort_label(&value);let current=value.clone();
    view!{<button class:active=move||effort()==current disabled=busy on:click=move |_|select(false,value.clone())>{label}</button>}
    }).collect_view()}</div></details>
    <div class="track" hidden=move||steps().len()<2 style=move||format!("--index:{}",position() as f32/steps().len().saturating_sub(1).max(1) as f32)>
    <div class="dots">{move||steps().into_iter().map(|v|view!{<b title=effort_label(&v)></b>}).collect_view()}</div>
    <input type="range" aria-label="Глубина рассуждения" aria-valuetext=move||effort_label(&effort()) disabled=busy min="0" max=move||steps().len().saturating_sub(1).to_string() step="1" prop:value=move||position().to_string()
    on:input=move|e|preview.set(steps().get(event_target_value(&e).parse::<usize>().unwrap_or_default()).cloned())
    on:change=move|e|{if let Some(v)=steps().get(event_target_value(&e).parse::<usize>().unwrap_or_default()){select(false,v.clone())}preview.set(None)}/>
    </div></div></details>
    <button class="dictate" hidden=!has_module("windows") title="Голосовой ввод Windows (Win + H)" aria-label="Голосовой ввод" disabled=busy on:click=move |_|{
        if let Some(el)=editor.get_untracked(){let _=el.focus();}
        spawn_local(async{if let Err(e)=call::<()>("dictate",Input::default()).await{notify(e)}})
    }><svg width="16" height="16" viewBox="0 0 16 16" stroke="currentColor" fill="none" stroke-width="1.25" stroke-linecap="round" aria-hidden="true">
        <rect x="5.25" y="1.5" width="5.5" height="8" rx="2.75"/><path d="M3 8a5.1 5.1 0 0 0 10 0M8 12.25v2.25"/>
    </svg></button>
    <button class="send" title="Отправить" aria-label="Отправить" hidden=pending disabled=move||busy.get()||(draft.with(|s|s.trim().is_empty())&&files.with(Vec::is_empty)) on:click=move |_|submit()>
    <svg width="16" height="16" viewBox="0 0 16 16" stroke="currentColor" fill="none" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 13.5v-11M3.5 7 8 2.5 12.5 7"/></svg></button>
    <button class="stop" title="Остановить ответ" aria-label="Остановить ответ" hidden=move||!pending.get() on:click=move |_|spawn_local(async{let _=call::<()>("stop",Input::default()).await;})></button></div>
    </div>
    <div class="modes glass" hidden=move||!welcome.get()><button class="active" on:click=move |_|focus()><i>""</i>"Чат"</button><button on:click=move |_|u.go(6)><i>""</i>"Инструменты"</button></div>
    </div></div>
    }
}

fn model_notice(id: String) -> impl IntoView {
    view! {<div class="model-notice" role="status"><span>"Модель изменена на "{pretty(&id)}</span></div>}
}

pub(super) fn effort_steps(config: &Config, catalog: &[(String, Vec<String>)]) -> Vec<String> {
    let mut steps = vec![String::new()];
    if config.is_secret() { return steps; }
    if !config.codex {
        if !config.model.is_empty() {
            steps.extend(["none", "low", "medium", "high"].map(String::from));
        }
    } else if config.model.is_empty() {
        // Automatic selection can use only levels shared by all eligible models.
        if let Some((_, first)) = catalog.first() {
            steps.extend(first.iter().filter(|v| catalog.iter().all(|(_, modes)| modes.contains(v))).cloned());
        }
    } else if let Some((_, modes)) = catalog.iter().find(|(id, _)| id == &config.model) {
        steps.extend(modes.iter().cloned());
    }
    steps
}

pub(super) fn effort_label(v: &str) -> String {
    match v {
        "" => "Авто",
        "none" => "Без рассуждений",
        "minimal" => "Минимальное",
        "low" => "Лёгкое",
        "medium" => "Стандартное",
        "high" => "Высокое",
        "xhigh" => "Углублённое",
        "max" => "Максимальное",
        "ultra" => "Ультра",
        "persistent" => "Длительное",
        other => other,
    }
    .to_owned()
}

pub(super) fn pretty(id: &str) -> String {
    if id.is_empty() {
        return "Авто".into();
    }
    if let Some(t) = id.strip_prefix("gpt-") {
        let mut words = t.split('-');
        let mut out = format!("GPT-{}", words.next().unwrap_or_default());
        for w in words {
            let mut chars = w.chars();
            if let Some(c) = chars.next() {
                out.push(' ');
                out.extend(c.to_uppercase());
                out.push_str(chars.as_str())
            }
        }
        out
    } else {
        id.into()
    }
}

fn sent_files(items:Files)->AnyView{
    if items.is_empty(){return ().into_any()}
    view!{<div class="sent-files">{items.into_iter().map(|(name,url)|{
        if url.starts_with("data:image/"){view!{<button class="preview-file" title=name.clone()><img loading="lazy" alt=name.clone() src=url/></button>}.into_any()}
        else if url.starts_with("data:text/plain;"){view!{<button class="preview-file" title=name.clone() data-text=url><span><i>""</i>{name.clone()}</span></button>}.into_any()}
        else{view!{<span title=name.clone()><i>""</i>{name.clone()}</span>}.into_any()}
    }).collect_view()}</div>}.into_any()
}
fn next_greeting()->String{
    let lines=[
    "Что создадим сегодня?","С чего начнём?","Что у тебя на уме?","О чём поговорим?","Какие планы на сегодня?",
    "Есть идея, которую давно хочется проверить?","Давай разберёмся вместе.","Что сегодня хочется попробовать?","Есть минутка поболтать?","Как проходит день?",
    "Нужен взгляд со стороны?","Давай начнём с самого интересного.","Какая задача сейчас главная?","Расскажи, что задумал.","Над чем поработаем?",
    "Что нового у тебя?","Готова слушать.","Чем могу помочь прямо сейчас?","Что будем придумывать?","Давай соберём мысли в кучу.",
    "Есть вопрос без ответа?","Какое дело давно ждёт своего часа?","Начнём с маленького шага?","Что хочется узнать?","Давай придумаем что-нибудь неожиданное.",
    "Продолжим работу или просто поболтаем?","Что тебя сегодня вдохновило?","Покажешь, над чем работаешь?","Нужна свежая идея?","Как настроение?",
    "Давай найдём простое решение.","Что сегодня в приоритете?","Может, устроим мозговой штурм?","Какие новости?","О чём думаешь в последнее время?",
    "Что хочется изменить?","Есть что обсудить?","Какой вопрос разберём первым?","Где пригодится моя помощь?","Давай посмотрим, что получится.",
    "Какую идею развиваем?","Что сегодня удивило?","Хочешь составить план?","Я здесь. Рассказывай.","Чем займёмся в этот раз?",
    "Какая мысль не даёт покоя?","С чем помочь сегодня?","Что бы ты хотел упростить?","Пойдём от идеи к делу?","Слушаю тебя."
    ];
    let mut bag=local("greetingBag").split(',').filter_map(|s|s.parse::<usize>().ok()).filter(|&n|n<lines.len()).collect::<Vec<_>>();
    if bag.is_empty(){
        bag=(0..lines.len()).collect();
        for n in (1..bag.len()).rev(){bag.swap(n,(js_sys::Math::random()*(n+1) as f64)as usize)}
        if local("greetingLast")==lines[*bag.last().unwrap()]{bag.reverse()}
    }
    let phrase=lines[bag.pop().unwrap()];
    remember("greetingLast",phrase);
    remember("greetingBag",&bag.iter().map(usize::to_string).collect::<Vec<_>>().join(","));
    phrase.into()
}
