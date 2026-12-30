use super::*;
use catalog::{Access, CATALOG, GROUPS};
pub fn settings(u: Ui) {
    u.ai_settings();
    request_animation_frame(move || {
        request_animation_frame(move || {
            if let Some(el) = document().get_element_by_id("assistant-tools") {
                el.scroll_into_view()
            }
        })
    });
}
#[component]
pub fn Permissions() -> impl IntoView {
    let u = ui();
    let p = u.prefs;
    let query = sig::<String>();
    let indexing = sig::<bool>();
    let enabled = move || p.with(|v| !v.general.tools.disabled);
    let matches = move |t: &catalog::Tool| {
        query.with(|q| {
            format!("{} {} {} {} {} {}", GROUPS[t.group], t.title, t.hint, t.key, t.argument, t.format)
                .to_lowercase()
                .contains(q.trim())
        })
    };
    let count = move || {
        p.with(|v| {
            CATALOG
                .iter()
                .filter(|t| t.access(&v.general.tools) != Access::Deny)
                .count()
        })
    };
    view! {
        <div class="card glass tool-settings" id="assistant-tools">
        <label class="row"><strong><i>""</i>" Инструменты в чате"</strong>
        <input type="checkbox" prop:checked=enabled on:change=move|e|p.update(|v|v.general.tools.disabled=!event_target_checked(&e))/></label>
        <small>"Результат получает выбранная модель. «Спрашивать» означает разрешение на одно действие. Изменения вступят в силу после сохранения."</small>
        <div class="tool-filter"><input type="search" placeholder="Найти инструмент" on:input=move|e|query.set(event_target_value(&e).to_lowercase())/>
        <small>{move||if enabled(){format!("Включено {} из {}",count(),CATALOG.len())}else{"Отключены".into()}}</small></div>
        <div hidden=move||CATALOG.iter().any(matches)>"Ничего не найдено"</div>
        {GROUPS.iter().enumerate().map(|(index,&title)|{
            let group=move||CATALOG.iter().filter(move|t|t.group==index);
            view!{
                <details class="tool-group" prop:open=move||index==0||!query.get().is_empty() hidden=move||!group().any(matches)>
                <summary>{title}<small>{move||p.with(|v|format!("{} / {}",group().filter(|t|t.access(&v.general.tools)!=Access::Deny).count(),group().count()))}</small></summary>
                {group().map(|t|{
                    let mode=move||p.with(|v|t.access(&v.general.tools));
                    view!{<label class="tool-rule" hidden=move||!matches(t)>
                        <span>{t.title}<small>{t.hint}</small></span>
                        <select aria-label=t.title disabled=move||!enabled() prop:value=move||match mode(){Access::Allow=>"allow",Access::Ask=>"ask",Access::Deny=>"deny"}
                            on:change=move|e|p.update(|v|{
                                let m=match event_target_value(&e).as_str(){"allow"=>Access::Allow,"ask"=>Access::Ask,_=>Access::Deny};
                                v.general.tools.rules.insert(t.key.into(),m);
                            })>
                            {(!t.sensitive()).then(||view!{<option value="allow">"Разрешить"</option>})}
                            <option value="ask">"Спрашивать"</option><option value="deny">"Запретить"</option>
                        </select>
                    </label>}
                }).collect_view()}
                {(index==0).then(||view!{<div class="tool-config">
                    <label>"Первый поисковик"<select prop:value=move||p.get().general.tools.search_provider on:change=move|e|p.update(|v|v.general.tools.search_provider=event_target_value(&e))>
                    <option value="">"Авто · DuckDuckGo Lite"</option><option value="Brave">"Brave"</option><option value="DuckDuckGo">"DuckDuckGo HTML"</option></select></label>
                    <small>"Если поиск недоступен или пуст, запрос перейдёт к следующему сервису. В Codex при разрешении поиска и чтения действует встроенный поиск."</small>
                </div>})}
                {(index==6).then(||view!{<small>"Войдите в Яндекс Музыку для Windows и добавьте треки в «Моя музыка». Команда «Включи музыку» выберет трек из коллекции. «Продолжи» снимет текущий плеер с паузы."</small>})}
                {(index==2).then(||view!{
                    <div class="tool-config">
                    <label>"Папка для поиска и чтения"<input placeholder="C:\\Documents" prop:value=move||p.get().general.folder on:input=move|e|p.update(|v|v.general.folder=event_target_value(&e))/></label>
                    <button class="pill" on:click=move|_|spawn_local(async move{
                        match work::<Option<String>>(op("tool_folder")).await{
                            Ok(Some(folder))=>p.update(|v|v.general.folder=folder),
                            Ok(None)=>{},Err(e)=>notify(e)
                        }
                    })>"Выбрать папку…"</button>
                    <label>"Исключённые папки, по одной в строке"<textarea rows="2" prop:value=move||p.get().general.exclude on:input=move|e|p.update(|v|v.general.exclude=event_target_value(&e))></textarea></label>
                    <button class="pill" disabled=move||indexing.get()||p.with(|v|v.general.folder.trim().is_empty()) on:click=move|_|{
                        indexing.set(true);
                        let prefs=Some(p.get_untracked());
                        spawn_local(async move{
                            match work::<Vec<String>>(Input{prefs,..op("index_files")}).await{
                                Ok(lines)=>notify(lines.join(" ")),Err(e)=>notify(e)
                            }
                            indexing.set(false)
                        })
                    }>{move||if indexing.get(){"Индексирую…"}else{"Обновить индекс"}}</button>
                    <small>"После смены папки обновите индекс. Если вложения запрещены, файлы и снимки недоступны."</small>
                    </div>
                })}
                {(index==5).then(||view!{<label>"Адрес доверенного сервера MCP"
                    <input placeholder="http://127.0.0.1:8080/mcp" prop:value=move||p.get().general.tools.mcp on:input=move|e|p.update(|v|v.general.tools.mcp=event_target_value(&e))/>
                    <small>"Streamable HTTP · 2025-06-18. Сервер выполняет команды со своими правами."</small>
                </label>})}
                </details>
            }
        }).collect_view()}
        <label class="row"><span>"Передавать весь каталог"<small>"По умолчанию локальная модель получает подходящие инструменты. Полный каталог занимает больше контекста."</small></span><input type="checkbox" prop:checked=move||p.get().general.tools.full_catalog on:change=move|e|p.update(|v|v.general.tools.full_catalog=event_target_checked(&e))/></label>
        </div>
    }
}

fn access_icon(mode: catalog::ApprovalMode) -> impl IntoView {
    use catalog::ApprovalMode::*;
    let path = match mode {
        Request => "M12 2.5 20 6v5c0 5-3 8-8 10.5C7 19 4 16 4 11V6Z M8.7 11.6l2.2 2.2 4.6-4.7",
        Auto => "M10 4c1.1 6.1 2.9 7.9 9 9-6.1 1.1-7.9 2.9-9 9-1.1-6.1-2.9-7.9-9-9 6.1-1.1 7.9-2.9 9-9Z M19 2v6 M16 5h6",
        Full => "M7 10V7a5 5 0 0 1 9.9-1 M6.5 10h11a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2Z M12 14v3",
    };
    view! {
        <svg class="access-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d=path/>
        </svg>
    }
}

#[component]
pub fn Quick(off: Sig<bool>) -> impl IntoView {
    use catalog::ApprovalMode::*;
    const MODES: [(catalog::ApprovalMode, &str, &str); 3] = [
        (Request, "Запрашивать разрешение", "Спрашивать перед выходом в интернет и записью файлов"),
        (Auto, "Подтверждать за меня", "Спрашивать только о потенциально опасных действиях"),
        (Full, "Полный доступ", "Интернет, файлы и управление ПК без подтверждений"),
    ];
    let u = ui();
    let mode = u.approval_mode;
    let select = move |value| {
        if u.busy.get_untracked() || mode.get_untracked() == value {
            return;
        }
        let id = u.page.with_untracked(|p| p.id);
        spawn_local(async move {
            if value == Full && mate_dialog("Разрешить полный доступ?", "", "access").await.as_string().is_none() {
                return;
            }
            if u.busy.get_untracked() || u.page.with_untracked(|p| p.id != id) {
                return;
            }
            u.busy.set(true);
            let input = Input {
                id,
                approval_mode: value,
                text: if id == 0 { u.draft.get_untracked() } else { String::new() },
                ..op("chat_approval")
            };
            match work::<Option<Page>>(input).await {
                Ok(Some(p)) => u.set_page(p),
                Ok(None) => mode.set(value),
                Err(e) => notify(format!("Не удалось сохранить режим доступа. {e}")),
            }
            u.busy.set(false);
        });
    };
    let more = sig::<bool>();
    let globally_off = move || {
        u.saved_prefs
            .with(|v| v.as_ref().is_none_or(|v| v.general.tools.disabled))
    };
    let active = move || !globally_off() && !off.get();
    let label = move || {
        if !active() { return "Инструменты выключены"; }
        MODES.iter().find(|m|m.0==mode.get()).unwrap().1
    };
    view! {
        <details class="tool-picker" on:toggle=move|_|more.set(false)>
        <summary title=label class:full=move||active()&&mode.get()==Full>
            {move||active().then(||access_icon(mode.get()))}<span>{label}</span>
        </summary>
        <div class="tool-quick glass">
        <div class="row"><strong>"Как подтверждать действия AI Mate?"</strong>
            <button aria-expanded=move||more.get().to_string() on:click=move|_|more.update(|v|*v=!*v)>{move||if more.get(){"Свернуть"}else{"Подробнее"}}</button>
        </div>
        <div role="group" aria-label="Режим подтверждения" hidden=move||more.get()||!active()>
        {MODES.into_iter().map(|(value,title,hint)|view!{
            <button class="tool-mode" class:full=value==Full aria-pressed=move||(mode.get()==value).to_string()
                disabled=u.busy on:click=move|_|select(value)>
                {access_icon(value)}
                <span>{title}<small>{hint}</small></span>
                <svg class="access-check" width="18" height="18" viewBox="0 0 18 18" fill="currentColor" aria-hidden="true">
                    <circle cx="9" cy="9" r="8.5"/><path d="m5.5 9 2.4 2.4 4.7-5" stroke="#262832" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
                </svg>
            </button>
        }).collect_view()}
        </div>
        <div class="tool-info" hidden=move||!more.get()&&active()>
            <label class="row">"Инструменты в чате"<input type="checkbox" prop:checked=active disabled=move||globally_off()||u.busy.get() on:change=move|e|off.set(!event_target_checked(&e))/></label>
            <small>{move||if globally_off(){"Выключены в настройках"}else if off.get(){"Отключены до включения или перезапуска"}else{"Режим сохраняется для этого чата даже после перезапуска. Автоматический режим разрешает поиск, чтение из выбранной папки и простые действия. Полный доступ отменяет запросы, включая снимки экрана и управление ПК. Явные запреты и исключения сохраняются."}}</small>
            <button class="tool-settings-link" on:click=move|_|settings(u)>"Настроить разрешения ›"</button>
        </div>
        </div>
        </details>
    }
}
pub fn decide(id: String, allow: bool) {
    spawn_local(async move {
        if let Err(e) = call::<()>(
            "tool_decision",
            Input {
                arg: id,
                ..op(if allow { "allow" } else { "deny" })
            },
        )
        .await
        {
            notify(e)
        }
    })
}
#[component]
pub fn Approval() -> impl IntoView {
    let u = ui();
    let approval = u.approval;
    let choose = move |allow| {
        if let Some(a) = approval.get_untracked() {
            approval.set(None);
            decide(a.id, allow);
        }
    };
    view! {
    {move||approval.get().map(|a|view!{
        <div class="tool-shade"><div class="tool-approval glass" role="dialog" aria-modal="true" aria-label="Подтверждение действия">
        <small>"Запрос разрешения · "{u.options.get().active.name}</small>
        <h3>{a.title}</h3><pre>{a.detail}</pre>
        <small>"Результат будет передан выбранной модели. Подтверждайте только запрошенные действия."</small>
        <div class="row"><button on:click=move|_|choose(false)>"Отклонить"</button>
        <button class="primary" on:click=move|_|choose(true)>"Разрешить один раз"</button></div>
        </div></div>
    })}
    }
}
fn count(n:usize)->String{
    let suffix=match (n%100,n%10){(11..=14,_)=>"команд",(_,1)=>"команда",(_,2..=4)=>"команды",_=>"команд"};
    format!("{n} {suffix}")
}
fn glyph(key:&str)->&'static str{
    match key{
        "search_web"|"read_page"|"open_url"=>"",
        "weather"=>"", "calculate"|"rates"=>"", "timer"|"remind"|"clock"=>"",
        "play_music"|"media"|"music_library"=>"", "volume"=>"",
        "emotion"|"animation"=>"", "launch"|"launch_app"|"list_apps"=>"",
        "read_file"|"find_files"|"list_directory"|"write_file"|"grep_files"=>"",
        "add_task"|"add_note"|"add_event"|"list_items"=>"", _=>""
    }
}
pub fn log(items: Vec<Activity>, live: bool) -> impl IntoView {
    let u=ui();
    let empty=items.is_empty();
    let done=items.iter().filter(|a|a.status=="done").count();
    let pending=items.iter().rev().find(|a|matches!(a.status.as_str(),"ask"|"running"));
    let (label,icon,mode)=if let Some(a)=pending{
        (format!("{}…",a.title),"","running")
    }else if done==items.len(){
        (format!("{} {}",if done%10==1&&done%100!=11{"Выполнена"}else{"Выполнено"},count(done)),"","done")
    }else if items.len()==1{
        (if items[0].status=="denied"{"Команда отклонена"}else{"Ошибка команды"}.to_owned(),"","error")
    }else{
        (format!("Выполнено {done} из {} команд",items.len()),"","error")
    };
    view!{
        <details class="tool-log" data-mode=mode hidden=empty open=live>
        <summary><i aria-hidden="true">{icon}</i>{label}</summary>
        <div class="tool-steps">
        {items.into_iter().map(|a|{
            let state=match a.status.as_str(){"done"=>"Готово","ask"=>"Жду разрешения","denied"=>"Отказ","error"=>"Ошибка",_=>"Выполняю…"};
            let duration=if a.elapsed_ms==0{String::new()}else if a.elapsed_ms<1000{format!("{} мс",a.elapsed_ms)}else{format!("{:.1} с",a.elapsed_ms as f64/1000.)};
            let key=if a.key.is_empty(){CATALOG.iter().find(|t|t.title==a.title).map(|t|t.key.to_string()).unwrap_or_default()}else{a.key};
            let title=if key.is_empty(){a.title.clone()}else{key.clone()};
            let failed=a.status=="error"||a.status=="denied";
            view!{<details class="tool-entry" data-state=a.status open=failed>
                <summary title=a.title.clone()><i aria-hidden="true">{glyph(&key)}</i><code>{title}</code><small>{state}</small><time>{duration}</time></summary>
                <div class="tool-report"><strong>{a.title}</strong>
                    <div class="tool-arg" hidden=a.detail.is_empty()>{a.detail.clone()}</div>
                    <div class="tool-result" hidden=a.outcome.is_empty()>{a.outcome.clone()}</div>
                    {a.sources.into_iter().map(|(title,url)|view!{
                        <button title=url.clone() on:click=move|_|u.run(Input{text:url.clone(),..op("source")})>{title}" ↗"</button>
                    }).collect_view()}
                </div>
            </details>}
        }).collect_view()}
        </div></details>
    }
}
