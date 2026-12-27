use super::*;
#[component]
pub fn Connections() -> impl IntoView {
    let u = ui();
    let Ui {
        cfg,
        options,
        models,
        busy,
        ..
    } = u;
    let ui_prefs=u.prefs;
    let connect = move |check| u.connect(check);
    type Catalog = Vec<(String, Vec<String>)>;
    let local = sig::<std::collections::BTreeMap<(String,String), Catalog>>();
    let generation = sig::<usize>();
    let searching = sig::<usize>();
    let detect = move || {
        generation.update(|n| *n += 1);
        let scan = generation.get_untracked();
        local.set(Default::default());
        searching.set(0);
        let mut profiles = options.get_untracked().profiles;
        let draft = cfg.get_untracked();
        profiles.retain(|p| p.name != draft.name || p.url != draft.url);
        profiles.push(draft);
        for config in profiles {
            let Ok(url) = web_sys::Url::new(config.url.trim()) else { continue };
            if config.codex || !matches!(url.hostname().as_str(), "localhost" | "127.0.0.1" | "[::1]") {
                continue;
            }
            searching.update(|n| *n += 1);
            spawn_local(async move {
                let key = (config.name.clone(), config.url.clone());
                let result = call::<Catalog>("models", Input { config, ..Default::default() }).await;
                if generation.get_untracked() != scan { return }
                searching.update(|n| *n -= 1);
                if cfg.with_untracked(|c| c.name == key.0 && c.url == key.1) {
                    models.set(result.as_ref().cloned().unwrap_or_default());
                }
                if let Ok(list) = result {
                    local.update(|all| { all.insert(key, list); });
                }
            });
        }
    };
    Effect::new(move |_| {
        if u.tab.get() == 4 && u.category.get() == 2 && options.with(|o| !o.profiles.is_empty()) {
            detect();
        }
    });
    let steps=move||{
        let c=cfg.get();
        let all=models.get();
        let mut values=vec![String::new()];
        if let Some((_,levels))=all.iter().find(|m|m.0==c.model){
            values.extend(levels.clone());
        }else if c.codex{
            values.extend(["low","medium","high"].into_iter().filter(|s|all.iter().all(|m|m.1.iter().any(|e|e==s))).map(str::to_owned))
        }
        values
    };
    let position=move||steps().iter().position(|v|*v==cfg.get().effort).unwrap_or_default();
    let model=move||chat::pretty(&cfg.get().model);
    let effort=move||chat::effort_label(&cfg.get().effort);
    view! {<fieldset id="model" class="glass" disabled=busy><h3>"Модель"</h3>
        <div class="row"><small aria-live="polite">{move || if searching.get() > 0 {
            "Поиск локальных моделей…".to_string()
        } else if local.with(|all| all.is_empty()) {
            "Локальные серверы не найдены".to_string()
        } else { format!("Локальных моделей: {}", local.with(|all| all.values().map(Vec::len).sum::<usize>())) }}</small>
        <button on:click=move |_|detect()>"Найти модели"</button></div>
        <label>"Профили"</label>
        <div class="profiles">{move ||options.get().profiles.into_iter().map(|p|{
        let name=p.name.clone();let selected=name.clone();
        let key=(name.clone(),p.url.clone());
        let lookup=key.clone();
        view!{<button class:active=move||cfg.get().name==selected on:click=move |_|{
            cfg.set(p.clone());
            models.set(local.with_untracked(|all|all.get(&lookup).cloned().unwrap_or_default()))
        }>{name}{move||local.with(|all|all.get(&key).map(|v|format!(" · {}",v.len())))}</button>}
        }).collect_view()}</div>
        <label hidden=move||cfg.get().codex||models.with(Vec::is_empty)>"Доступные модели"
        <select on:change=move|e|{
            let id=event_target_value(&e);
            if !id.is_empty(){cfg.update(|c|{c.model=id;c.effort.clear()})}
        }>
        <option value="" disabled prop:selected=move||cfg.with(|c|!models.with(|v|v.iter().any(|m|m.0==c.model)))>"Выберите модель"</option>
        {move||models.get().into_iter().map(|(id,_)|{
            let current=id.clone();
            view!{<option value=id prop:selected=move||cfg.with(|c|c.model==current)>{id.clone()}</option>}
        }).collect_view()}</select></label>
        <label>"Название профиля"<input prop:value=move ||cfg.get().name on:input=move |e|cfg.update(|c|c.name=event_target_value(&e))/></label>
        <div hidden=move ||cfg.get().codex>
        <label>"Адрес API"<input placeholder="https://…/v1" prop:value=move ||cfg.get().url on:input=move |e|{
        cfg.update(|c|{c.url=event_target_value(&e);c.key.clear();c.remember=false});models.set(vec![])
        } on:change=move |_|detect()/></label>
        <label>"Ключ API"<input type="password" autocomplete="off" placeholder=move ||if cfg.get().remember{"Сохранён · введите для замены"}else{"Если требуется"} prop:value=move ||cfg.get().key on:input=move |e|cfg.update(|c|c.key=event_target_value(&e))/></label>
        <label><input type="checkbox" prop:checked=move ||cfg.get().remember on:change=move |e|cfg.update(|c|c.remember=event_target_checked(&e))/>" Сохранить ключ с помощью Windows DPAPI"</label>
        </div>
        <small hidden=move ||!cfg.get().codex>"Используется вход в ChatGPT через Codex CLI."</small>
    <div class="row config-picker"><strong>"Модель и мышление"</strong>
    <details class="thinking"><summary>{model}<span>{effort}</span>" ⌄"</summary>
    <div class="efforts"><details class="models"><summary><i>""</i>{model}<span>{effort}</span>" ›"</summary>
    <div class="choices"><button on:click=move |_|connect(true)>"Обновить модели"</button>
    {move||{let mut ids=models.get().into_iter().map(|m|m.0).collect::<Vec<_>>();if cfg.get().codex{ids.insert(0,String::new())}
    ids.into_iter().map(|id|{let label=chat::pretty(&id);let current=id.clone();view!{<button class:active=move||cfg.get().model==current on:click=move |_|cfg.update(|c|{c.model=id.clone();c.effort.clear()})>{label}</button>}}).collect_view()}}
    <hr/>{move||steps().into_iter().map(|value|{let label=chat::effort_label(&value);let current=value.clone();view!{<button class:active=move||cfg.get().effort==current on:click=move |_|cfg.update(|c|c.effort=value.clone())>{label}</button>}}).collect_view()}</div></details>
    <div class="track" hidden=move||steps().len()<2 style=move||format!("--index:{}",position() as f32/steps().len().saturating_sub(1).max(1) as f32)>
    <div class="dots">{move||steps().into_iter().map(|v|view!{<b title=chat::effort_label(&v)></b>}).collect_view()}</div>
    <input type="range" aria-label="Глубина рассуждения" min="0" max=move||steps().len().saturating_sub(1).to_string() step="1" prop:value=move||position().to_string()
    on:input=move|e|{if let Some(v)=steps().get(event_target_value(&e).parse::<usize>().unwrap_or_default()){cfg.update(|c|c.effort=v.clone())}}/>
    </div></div></details></div>
    <label hidden=move||cfg.get().codex>"ID модели"<input list="catalog" placeholder="Введите ID или выберите из каталога" prop:value=move ||cfg.get().model on:input=move |e|cfg.update(|c|c.model=event_target_value(&e))/></label>
    <datalist id="catalog">{move ||models.get().into_iter().map(|m|view!{<option value=m.0></option>}).collect_view()}</datalist>
    <div hidden=move||cfg.get().codex>
    <label>"Temperature · "{move||cfg.get().temperature.map(|v|format!("{:.1}",v as f32/10.)).unwrap_or("Авто".into())}
    <input type="range" min="0" max="20" prop:value=move||cfg.get().temperature.unwrap_or(10).to_string() on:input=move|e|cfg.update(|p|p.temperature=event_target_value(&e).parse().ok())/></label>
    <label>"Top P · "{move||cfg.get().top_p.map(|v|format!("{}%",v)).unwrap_or("Авто".into())}
    <input type="range" min="1" max="100" prop:value=move||cfg.get().top_p.unwrap_or(100).to_string() on:input=move|e|cfg.update(|p|p.top_p=event_target_value(&e).parse().ok())/></label>
    <button on:click=move |_|cfg.update(|p|{p.temperature=None;p.top_p=None})>"По умолчанию"</button></div>
    <details class="advanced" prop:open=move||ui_prefs.get().general.expanded><summary>"Расширенные настройки"</summary><label>"Резервная модель"<input list="catalog" placeholder="Не использовать" prop:value=move||cfg.get().fallback on:input=move|e|cfg.update(|p|p.fallback=event_target_value(&e))/></label></details>
    <div class="profiles"><button on:click=move |_|connect(true)>"Проверить и загрузить модели"</button>
        <button class="primary" on:click=move |_|connect(false)>"Применить"</button>
    <button on:click=move |_|{let config=cfg.get_untracked();spawn_local(async move{if mate_dialog(&format!("Удалить профиль «{}» и сохранённый ключ?",config.name),"","delete").await.is_string(){
     match call::<Options>("forget",Input{config,..Default::default()}).await{
     Ok(o)=>{cfg.set(o.active.clone());options.set(o);models.set(vec![])},Err(e)=>notify(e)
     }}})
    }>"Удалить профиль"</button></div>
        </fieldset>}
}
#[component]
pub fn Extra() -> impl IntoView {
    let u = ui();
    let Ui {
        tab, page, draft, ..
    } = u;
    view! {
    <section hidden=move||tab.get()<5><div class="content" class:memory-wide=move||tab.get()==5>
    <div hidden=move||tab.get()!=5 id="memory-page"><div id="memory-editor"
        data-chat=move||page.with(|p|p.id.to_string())
        data-provider=move||u.options.with(|o|o.active.name.clone())
        data-history=move||(!u.prefs.get().general.no_context).to_string()></div>
    <details class="card glass"><summary>"История диалогов"</summary>
    <h3>"Диалоги на устройстве · "{move||page.with(|p|p.chats.len())}</h3>
    <h3>"Сообщения в этом чате · "{move||page.with(|p|p.turns.len()*2)}</h3>
    <p>"При включённой истории для ответа используются до 12 последних пар сообщений текущего подключения. Граф памяти общий для всех подключений."</p>
    <button class="pill" on:click=move |_|u.go(0)>"Открыть текущий чат"</button></details></div>
    <div hidden=move||tab.get()!=6><h2>"Инструменты"</h2><div class="card glass"><h3>"ChatGPT Dots"</h3>
    <p>"Войдите в ChatGPT под тем же аккаунтом и выберите своё рабочее пространство. Переписка с Альмой останется в ChatGPT. AI Mate не читает её и не отправляет черновик автоматически."</p>
    <button class="pill" on:click=move |_|u.go(8)>"Открыть Dots в AI Mate"</button><button on:click=move |_|u.run(op("dots"))>"В браузере ↗"</button>
    <button disabled=move||draft.with(String::is_empty) on:click=move |_|{u.run(Input{text:draft.get_untracked(),..op("copy")});u.go(8)}>"Скопировать черновик и открыть"</button></div></div>
    <div hidden=move||tab.get()!=7><h2>"Сценарии"</h2><div class="card glass"><h3>"Редактор сценариев"</h3>"В разработке"</div></div>
    </div></section>}
}
#[component]
pub fn Settings() -> impl IntoView {
    let u = ui();
    let Ui { tab, prefs: p, .. } = u;
    let cat = u.category;
    let search = sig::<String>();
    let names=["Общее","Внешний вид","ИИ","Персонаж","Оверлей и виджеты","О приложении","Конфиденциальность"];
    let groups:[&[(&str,&str)];7]=[
        &[("language","Язык и интерфейс"),("startup","Запуск и система"),("browser","Браузер и приложения"),("discord","Discord")],
        &[("personal","Фон"),("font","Размер текста")],
        &[("model","Модель"),("personality","Личность"),("abilities","Возможности"),("memory","Агенты и память")],
        &[("characters","Персонажи"),("animation","Анимации"),("look","Облик"),("behavior","Поведение"),("onscreen","На экране"),("extra","Дополнительно")],
        &[],&[],&[]
    ];
    let keywords=["Автозапуск Windows закрытие трей","фото градиент масштаб","профили провайдеры подключения инструкция","VRM компаньон редактор","рабочий стол","Версия выход","приватность история"];
    view! {
    <section class="settings" hidden=move||tab.get()!=4>
    <aside class="glass"><input placeholder="Поиск настроек…" on:input=move|e|search.set(event_target_value(&e))/>
    {[0usize,1,4,2,3,6,5].into_iter().map(|i|{
        let name=names[i];let group=groups[i];
        view!{<div hidden=move||{let q=search.get().to_lowercase();!format!("{} {}",name,keywords[i]).to_lowercase().contains(&q)&&!group.iter().any(|g|g.1.to_lowercase().contains(&q))}>
        <button class="category" class:active=move||cat.get()==i on:click=move |_|cat.set(i)><i>{["","","","","","",""][i]}</i>{name}</button>
        <div class="subnav" hidden=move||cat.get()!=i||group.is_empty()>{group.iter().map(|&(id,title)|view!{<button data-jump=id>{title}</button>}).collect_view()}</div></div>}
    }).collect_view()}</aside>
    <div class="content"><h2>{move||names[cat.get()]}</h2>
    <div hidden=move||cat.get()!=0><general::GeneralSettings/></div>
    <div id="personal" hidden=move||cat.get()!=1>
    <div id="wall-preview"><div></div></div>
    <div class="card glass"><div class="row"><strong>"Персонализируйте фон"</strong>
    <select id="wall-mode"><option value="photo">"Фото"</option><option value="gradient">"Лава-лампа"</option><option value="solid">"Сплошной цвет"</option><option value="slide">"Слайд-шоу"</option></select></div>
    <div id="pictures"><p>"Изображения"</p><div id="gallery"></div>
    <div class="row">"Выберите фотографию"<label class="pill plus upload">"Обзор фотографий"<input id="wall-file" type="file" hidden accept="image/jpeg,image/png,image/webp"/></label></div>
    <div class="row">"Размер изображения"<select id="wall-fit"><option value="cover">"Заполнение"</option><option value="contain">"По размеру"</option><option value="fill">"Растянуть"</option><option value="none">"По центру"</option></select></div>
    <label class="row" id="slide-speed">"Смена изображения"<select id="wall-delay"><option value="60">"1 минута"</option><option value="600">"10 минут"</option><option value="1800">"30 минут"</option></select></label>
    </div><label class="row" id="palette">"Цвет фона"<input type="color" id="wall-color"/></label></div></div>
    <div id="font" class="card glass" hidden=move||cat.get()!=1><h3>"Размер текста · "{move||16+p.get().scale}" px"</h3><input type="range" min="-3" max="8" prop:value=move||p.get().scale.to_string() on:input=move|e|p.update(|v|v.scale=event_target_value(&e).parse().unwrap_or_default())/>
    <p style:font-size=move||format!("{}px",16+p.get().scale)>"Так выглядит сообщение в чате."</p></div>
    <div hidden=move||cat.get()!=2><Connections/>
    <div class="card glass" id="personality"><h3>"Личность"</h3><label>"Имя"<input prop:value=move||p.get().name on:input=move|e|p.update(|v|v.name=event_target_value(&e))/></label>
    <small>"В инструкции используйте {name}. При отправке оно заменится именем из поля выше."</small>
    <label>"Инструкция"<textarea rows="7" prop:value=move||p.get().instruction on:input=move|e|p.update(|v|v.instruction=event_target_value(&e))></textarea></label>
    <button on:click=move |_|p.update(|v|v.instruction=DEFAULT_INSTRUCTION.into())>"Восстановить инструкцию"</button></div>
    <div class="card glass" id="abilities"><h3>"Возможности"</h3>
    <label class="row">"Разрешить вложения в чате"<input type="checkbox" prop:checked=move||!p.get().general.block_files on:change=move|e|p.update(|v|v.general.block_files=!event_target_checked(&e))/></label>
    <button class="pill" on:click=move |_|u.go(6)>"Инструменты и ChatGPT Dots"</button></div>
    <div class="card glass" id="memory"><h3>"Агенты и память"</h3>
    <label class="row">"Использовать историю для ответов"<input type="checkbox" prop:checked=move||!p.get().general.no_context on:change=move|e|p.update(|v|v.general.no_context=!event_target_checked(&e))/></label>
    <button class="pill" on:click=move |_|u.go(5)>"Память на устройстве"</button></div></div>
    <div hidden=move||cat.get()!=3><Characters/></div>
    <div class="card glass" hidden=move||cat.get()!=4><h3>"Виджеты рабочего стола"</h3><button class="pill" on:click=move |_|u.go(1)>"Открыть рабочий стол"</button>
    <button class="pill" on:click=move |_|cat.set(3)>"Настроить компаньона"</button></div>
    <div class="card glass" hidden=move||cat.get()!=6><h3>"Данные на устройстве"</h3><p>"История хранится на этом ПК. Для прогноза по геолокации округлённые координаты передаются Open-Meteo и BigDataCloud. В виджете погоды можно указать город вручную."</p><button class="pill" on:click=move |_|u.go(5)>"Открыть память"</button></div>
    <div class="card glass" hidden=move||cat.get()!=5><h3>"AI Mate · Tauri"</h3><p>"Версия "{env!("CARGO_PKG_VERSION")}</p></div>
    <div class="row"><button id="save-preferences" class="primary" on:click=move |_|u.save()>"Сохранить"</button></div>
    </div></section>}
}
#[component]
fn Portrait(file: String) -> impl IntoView {
    let src = sig::<String>();
    let failed = sig::<bool>();
    spawn_local(async move {
        match work::<String>(Input {
            text: file.clone(),
            ..op("portrait")
        })
        .await
        {
            Ok(data) => { let _ = src.try_set(data); }
            Err(error) => {
                if failed.try_set(true).is_none() {
                    notify(format!("{file} · {error}"));
                }
            }
        }
    });
    view! {<div class="portrait"><i hidden=move||!src.with(String::is_empty)>""</i><small hidden=move||!src.with(String::is_empty)>{move||if failed.get(){"Нет превью"}else{"Загрузка…"}}</small><img hidden=move||src.with(String::is_empty) src=src alt=""/></div>}
}
#[component]
pub fn Characters() -> impl IntoView {
    let u = ui();
    let Ui {
        scene: s,
        tab,
        prefs,
        ..
    } = u;
    let chosen=RwSignal::new(local("lastVrm"));
    let busy=sig::<bool>();
    let polling=sig::<bool>();
    let epoch=sig::<usize>();
    let run=move|cmd:&'static str,file:String|{
        let poll=cmd=="poll";
        if busy.get_untracked() || (poll && polling.get_untracked()){return}
        if poll{polling.set(true)}else{busy.set(true);epoch.update(|n|*n+=1)}
        let token=epoch.get_untracked();
        spawn_local(async move{
            let result=work::<SceneInfo>(Input{arg:cmd.into(),config:Config{model:file,..Default::default()},..op("scene")}).await;
            if poll{polling.set(false)}else{busy.set(false)}
            if token!=epoch.get_untracked(){return}
            match result{
                Ok(info)=>{
                    if info.visible || !info.models.contains(&chosen.get_untracked()){
                        let active=if info.file.is_empty(){info.models.first().cloned().unwrap_or_default()}else{info.file.clone()};
                        if active!=chosen.get_untracked(){remember("lastVrm",&active);chosen.set(active)}
                    }
                    if info!=s.get_untracked(){s.set(info)}
                }
                Err(e)=>{if !poll{notify(e)}else if s.get_untracked().visible{s.update(|v|v.visible=false)}}
            }
            if let Ok(messages)=work::<Vec<String>>(op("notices")).await{for m in messages{notify(m)}}
        });
    };
    Effect::new(move||if u.toggle_actor.get()>0 {
        if s.get_untracked().visible{run("disable",String::new())}
        else{run("enable",chosen.get_untracked())}
    });
    let active=move||tab.get()==4&&u.category.get()==3;
    let visible=move||s.with(|v|v.visible);
    let models=Memo::new(move |_|s.with(|v|v.models.clone()));
    let tick=sig::<usize>();
    Effect::new(move |_|if active(){run("poll",String::new())});
    set_interval(move||{
        tick.update(|n|*n+=1);
        if (tab.get_untracked()==4&&u.category.get_untracked()==3)||tick.get_untracked()%8==0{run("poll",String::new())}
    },Duration::from_millis(750));
    view!{
    <div id="characters" class="row glass companion"><strong class:on=visible>{move||if busy.get(){"Загрузка…"}else if visible(){"Включен"}else{"Отключен"}}</strong>
    <label>"Включить компаньона"<input type="checkbox" disabled=busy prop:checked=move||{busy.get();visible()} on:change=move|e|{
        if event_target_checked(&e){
            let file=chosen.get_untracked();
            run("enable",file)
        }else{run("disable",String::new())}
    }/></label></div>
    <div class="glass card cast"><h3>"Персонажи"</h3>
    <p>"Кем я могу выглядеть. Выберите персонажа для рабочего стола. Если компаньон отключён, я запомню выбор до следующего включения."</p>
    <small hidden=move||!models.get().is_empty()>"Библиотека недоступна. Включите компаньона или добавьте VRM в assets/models редактора."</small>
    <div class="portraits">{move||{
        if !active(){return Vec::new()}
        models.get().into_iter().map(|file|{
            let title=file.clone();let f=file.clone();
            let label=file.rsplit(['/','\\']).next().and_then(|n|n.rsplit_once('.')).map_or(file.as_str(),|v|v.0).to_owned();
            let slug=label.to_lowercase().replace([' ','_'],"-");
            let selected=move||chosen.get()==f;let badge=selected.clone();
            view!{<button title=label.clone() class:active=selected disabled=busy on:click=move |_|{
                if s.get_untracked().visible{run("choose",title.clone())}
                else{remember("lastVrm",&title);chosen.set(title.clone())}
            }><Portrait file=file/><div class="vrm-name"><strong>{label.clone()}</strong><span>"3D"</span></div>
            <small>"model"</small><code>{slug}</code><span class="badge" hidden=move||!badge()>{move||if visible(){"На экране"}else{"Был последним"}}</span></button>}
        }).collect::<Vec<_>>()
    }}</div></div>
    <div class="glass card" id="animation"><h3>"Анимации"</h3>
    <label class="row">"Реакция на ответ"<input type="checkbox" prop:checked=move||prefs.get().smile on:change=move|e|prefs.update(|v|v.smile=event_target_checked(&e))/></label></div>
    <div class="glass card" id="look"><h3>"Облик"</h3><p>{move||chosen.get()}</p><button class="pill" on:click=move |_|run("editor",String::new())>"Открыть редактор"</button></div>
    <div class="glass card" id="behavior"><h3>"Поведение"</h3><button class="pill" on:click=move |_|u.ai_settings()>"Настроить личность в разделе ИИ"</button></div>
    <div class="glass card" id="onscreen"><h3>"На экране"</h3>
    <label class="row">"Показывать начало ответа над персонажем"<input type="checkbox" prop:checked=move||prefs.get().reactions on:change=move|e|prefs.update(|v|v.reactions=event_target_checked(&e))/></label></div>
    <div class="glass card" id="extra"><h3>"Дополнительно"</h3><label>"При закрытии окна"
    <select prop:value=move||prefs.get().close.to_string() on:change=move|e|prefs.update(|v|v.close=event_target_value(&e).parse().unwrap_or_default())>
    <option value="0">"Сворачивать в трей"</option><option value="1">"Завершать работу"</option><option value="2">"Оставлять только персонажа"</option></select></label></div>
    }
}
