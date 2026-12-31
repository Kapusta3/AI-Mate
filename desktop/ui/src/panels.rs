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
    let expanded = move || ui_prefs.with(|p| p.general.expanded);
    let alma = move || cfg.with(Config::is_alma);
    let secret = move || cfg.with(Config::is_secret);
    let switching = sig::<bool>();
    Effect::new(move |_| {
        if expanded() || !options.with(|o|o.active.is_secret()) {
            switching.set(false);
            return
        }
        if busy.get() || switching.get_untracked() { return }
        let current = options.get_untracked();
        if let Some(local) = current.profiles.into_iter().find(|c|c.codex && c.url.is_empty()) {
            switching.set(true);
            cfg.set(local);
            models.set(vec![]);
            notify("Скрытый провайдер выключен. Выбран локальный ChatGPT · Codex.".into());
            connect(false);
        }
    });
    type Catalog = Vec<(String, Vec<String>)>;
    let local = sig::<std::collections::BTreeMap<(String,String), Catalog>>();
    let generation = sig::<usize>();
    let searching = sig::<usize>();
    let pending_provider = sig::<bool>();
    let choose_only = move || {
        if pending_provider.get_untracked() && models.with_untracked(|v|v.len()==1) {
            let id=models.get_untracked()[0].0.clone();
            cfg.update(|c|{c.model=id;c.effort.clear()});
            pending_provider.set(false);
            connect(false);
        }
    };
    Effect::new(move |_| {
        if pending_provider.get() && models.with(|v|v.len()==1) && !busy.get() { choose_only() }
    });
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
    let ready=Memo::new(move |_| !options.with(|o|o.profiles.is_empty()));
    Effect::new(move |_| {
        if u.tab.get() == 4 && u.category.get() == 2 && ready.get() {
            detect();
        }
    });
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    let password = NodeRef::<leptos::html::Input>::new();
    let remember = NodeRef::<leptos::html::Input>::new();
    let ask_password = move || {
        remember.get_untracked().unwrap().set_checked(cfg.with_untracked(|c| c.remember));
        let _ = dialog.get_untracked().unwrap().show_modal();
    };
    let model_picker = move || view! {
        <label>"Модель"
        <select on:change=move|e|{
            let id=event_target_value(&e);
            pending_provider.set(false);
            cfg.update(|c|{c.model=id;c.effort.clear()});
            connect(false)
        }>
        {move||cfg.with(|c|(!c.codex || c.url.is_empty()).then(||view!{
            <option value="" disabled=!c.codex prop:selected=c.model.is_empty()>
            {if c.codex{"Автоматически"}else{"Выберите модель"}}</option>
        }))}
        {move||{
            let id=cfg.get().model;
            (!id.is_empty() && !models.with(|v|v.iter().any(|m|m.0==id))).then(||view!{<option value=id.clone() selected>{id.clone()}</option>})
        }}
        {move||models.get().into_iter().map(|(id,_)|{
            let current=id.clone();
            view!{<option value=id prop:selected=move||cfg.with(|c|c.model==current)>{id.clone()}</option>}
        }).collect_view()}</select></label>
        <div class="row catalog-actions"><small>{move||if !alma() && searching.get()>0 {"Поиск моделей…"}else if pending_provider.get() {"Выберите модель или введите ID"}else{"Выбор применяется автоматически"}}</small>
        <button on:click=move |_|connect(true)><i>""</i>"Обновить список"</button></div>
    };
    view! {<fieldset id="model" class="glass" disabled=busy>
        <h3><i>""</i>"Провайдер и модель"</h3>
        <label>"Провайдер ИИ"
        <select on:change=move |e|{
            let name=event_target_value(&e);
            if let Some(p)=options.get_untracked().profiles.into_iter().find(|p|p.name==name){
                let key=(p.name.clone(),p.url.clone());
                let needs_model=!p.codex && p.model.is_empty();
                let needs_password=p.is_alma() && !p.remember;
                pending_provider.set(needs_model);
                cfg.set(p);
                models.set(local.with_untracked(|all|all.get(&key).cloned().unwrap_or_default()));
                if needs_password { ask_password() } else if !needs_model { connect(false) }
            }
        }>
        {move||{let show=expanded();options.get().profiles.into_iter().filter(|p|show || !p.is_secret()).map(|p|{
            let name=p.name;let selected=name.clone();
            view!{<option value=name.clone() prop:selected=move||cfg.with(|c|c.name==selected)>{name.clone()}</option>}
        }).collect_view()}}</select></label>
        <div hidden=move||!alma()>
            <button class="primary" on:click=move |_|ask_password()>
                {move||if cfg.get().remember {"Изменить пароль"} else {"Ввести пароль"}}
            </button>
            <details class="advanced" prop:open=expanded>
                <summary>"Расширенные настройки"</summary>
                {move||alma().then(model_picker)}
            </details>
        </div>
        <dialog node_ref=dialog class="mate-dialog alma-dialog" aria-labelledby="alma-title"
            on:close=move |_|password.get_untracked().unwrap().set_value("")>
            <form on:submit=move |e|{
                e.prevent_default();
                let mut config=cfg.get_untracked();
                config.key=password.get_untracked().unwrap().value();
                config.remember=remember.get_untracked().unwrap().checked();
                dialog.get_untracked().unwrap().close();
                u.connect_config(config,false);
            }>
                <h3 id="alma-title">"Пароль Alma AI"</h3>
                <input node_ref=password type="password" autocomplete="off" autofocus required
                    aria-labelledby="alma-title" placeholder="Введите пароль"/>
                <label><input node_ref=remember type="checkbox"/>"Запомнить на этом ПК (Windows DPAPI)"</label>
                <div><button type="button" on:click=move |_|dialog.get_untracked().unwrap().close()>"Отмена"</button>
                <button class="primary" type="submit">"Подключиться"</button></div>
            </form>
        </dialog>
        {move||(!alma()).then(model_picker)}
        <label hidden=move||cfg.get().codex || secret()>"ID модели"<input placeholder="Введите ID вручную" prop:value=move ||cfg.get().model on:change=move |e|{
            let id=event_target_value(&e);
            if !id.trim().is_empty(){pending_provider.set(false);cfg.update(|c|{c.model=id;c.effort.clear()});connect(false)}
        }/></label>
    <details class="advanced" hidden=secret><summary>"Настройки подключения"</summary>
    <label>"Название профиля"<input prop:value=move ||cfg.get().name on:input=move |e|cfg.update(|c|c.name=event_target_value(&e))/></label>
    <div hidden=move||cfg.get().codex>
        <label>"Адрес API"<input placeholder="https://…/v1" prop:value=move ||cfg.get().url on:input=move |e|{
        pending_provider.set(false);cfg.update(|c|{c.url=event_target_value(&e);c.key.clear();c.remember=false});models.set(vec![])
        } on:change=move |_|detect()/></label>
        <label>"Ключ API"<input type="password" autocomplete="off" placeholder=move ||if cfg.get().remember{"Сохранён · введите для замены"}else{"Если требуется"} prop:value=move ||if cfg.get().codex{String::new()}else{cfg.get().key} on:input=move |e|cfg.update(|c|c.key=event_target_value(&e))/></label>
        <label><input type="checkbox" prop:checked=move ||cfg.get().remember on:change=move |e|cfg.update(|c|c.remember=event_target_checked(&e))/>" Сохранить ключ с помощью Windows DPAPI"</label>
    </div>
    <small hidden=move ||!cfg.with(|c|c.codex && c.url.is_empty())>"Используется вход в ChatGPT через Codex CLI."</small>
    <datalist id="catalog">{move ||models.get().into_iter().map(|m|view!{<option value=m.0></option>}).collect_view()}</datalist>
    <div hidden=move||cfg.get().codex>
    <label>"Temperature · "{move||cfg.get().temperature.map(|v|format!("{:.1}",v as f32/10.)).unwrap_or("Авто".into())}
    <input type="range" min="0" max="20" prop:value=move||cfg.get().temperature.unwrap_or(10).to_string() on:input=move|e|cfg.update(|p|p.temperature=event_target_value(&e).parse().ok())/></label>
    <label>"Top P · "{move||cfg.get().top_p.map(|v|format!("{}%",v)).unwrap_or("Авто".into())}
    <input type="range" min="1" max="100" prop:value=move||cfg.get().top_p.unwrap_or(100).to_string() on:input=move|e|cfg.update(|p|p.top_p=event_target_value(&e).parse().ok())/></label>
    <button on:click=move |_|cfg.update(|p|{p.temperature=None;p.top_p=None})>"По умолчанию"</button></div>
    <details class="advanced" hidden=move||cfg.with(|c|c.codex && !c.url.is_empty()) prop:open=move||ui_prefs.get().general.expanded><summary>"Расширенные настройки"</summary><label>"Резервная модель"<input list="catalog" placeholder="Не использовать" prop:value=move||cfg.get().fallback on:input=move|e|cfg.update(|p|p.fallback=event_target_value(&e))/></label></details>
    <div class="profiles">
        <button class="primary" on:click=move |_|connect(false)>"Сохранить профиль"</button>
    <button on:click=move |_|{let config=cfg.get_untracked();spawn_local(async move{if mate_dialog(&format!("Удалить профиль «{}» и сохранённый ключ?",config.name),"","delete").await.is_string(){
     match call::<Options>("forget",Input{config,..Default::default()}).await{
     Ok(o)=>{pending_provider.set(false);cfg.set(o.active.clone());options.set(o);models.set(vec![])},Err(e)=>notify(e)
     }}})
    }>"Удалить профиль"</button></div></details>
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
    <h3>"Диалоги на устройстве · "{move||u.chats.with(Vec::len)}</h3>
    <h3>"Сообщения в этом чате · "{move||page.with(|p|p.turns.len()*2)}</h3>
    <p>"При включённой истории для ответа используются до 12 последних пар сообщений текущего подключения. Граф памяти общий для всех подключений."</p>
    <button class="pill" on:click=move |_|u.go(0)>"Открыть текущий чат"</button></details></div>
    <div hidden=move||tab.get()!=6><h2>"Инструменты"</h2><div class="card glass" hidden=!has_module("assistant")><h3>"Инструменты в чате"</h3><p>"Веб-поиск, расчёты, память, управление Windows и реакции персонажа."</p><button class="pill" on:click=move |_|tools::settings(u)>"Настроить разрешения ›"</button></div><div class="card glass"><h3>"ChatGPT Dots"</h3>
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
    let changed = Memo::new(move |_| {
        u.saved_prefs.with(|saved| saved.as_ref().is_some_and(|s| p.with(|current| current != s)))
    });
    let search = sig::<String>();
    let names=["Общее","Внешний вид","ИИ","Персонаж","Оверлей и виджеты","О приложении","Конфиденциальность","Голос и озвучка"];
    let groups:[&[(&str,&str)];8]=[
        &[("language","Язык и интерфейс"),("startup","Запуск и система"),("browser","Браузер и приложения"),("discord","Discord")],
        &[("personal","Фон"),("font","Размер текста")],
        &[("model","Провайдер и модель"),("personality","Личность"),("assistant-tools","Инструменты"),("abilities","Возможности"),("memory","Агенты и память")],
        &[("characters","Персонажи"),("animation","Анимации"),("look","Облик"),("behavior","Поведение"),("onscreen","На экране"),("extra","Дополнительно")],
        &[],&[],&[],&[("voice","Синтез речи (TTS)")]
    ];
    let keywords=["Автозапуск Windows закрытие трей","фото градиент масштаб","профили провайдеры подключения инструкция","VRM компаньон редактор","рабочий стол","Версия выход обновления автообновление","приватность история","ТТС Supertonic громкость скорость синхронизация губ"];
    view! {
    <section class="settings" hidden=move||tab.get()!=4>
    <aside class="glass"><input placeholder="Поиск настроек…" on:input=move|e|search.set(event_target_value(&e))/>
    {[0usize,1,4,2,3,VOICE_CATEGORY,6,5].into_iter().filter(|i|*i!=4 || has_module("widgets")).map(|i|{
        let name=names[i];let group=groups[i];
        view!{<div hidden=move||{let q=search.get().to_lowercase();!format!("{} {}",name,keywords[i]).to_lowercase().contains(&q)&&!group.iter().any(|g|g.1.to_lowercase().contains(&q))}>
        <button class="category" class:active=move||cat.get()==i on:click=move |_|cat.set(i)><i>{["","","","","","","",""][i]}</i>{name}</button>
        <div class="subnav" hidden=move||cat.get()!=i||group.is_empty()>{group.iter().filter(|(id,_)|*id!="assistant-tools" || has_module("assistant")).map(|&(id,title)|view!{<button data-jump=id>{title}</button>}).collect_view()}</div></div>}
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
    {has_module("assistant").then(|| view!{<tools::Permissions/>})}
    <div class="card glass" id="abilities"><h3>"Возможности"</h3>
    <label class="row">"Разрешить вложения в чате"<input type="checkbox" prop:checked=move||!p.get().general.block_files on:change=move|e|p.update(|v|v.general.block_files=!event_target_checked(&e))/></label>
    <button class="pill" on:click=move |_|u.go(6)>"Инструменты и ChatGPT Dots"</button></div>
    <div class="card glass" id="memory"><h3>"Агенты и память"</h3>
    <label class="row">"Использовать историю для ответов"<input type="checkbox" prop:checked=move||!p.get().general.no_context on:change=move|e|p.update(|v|v.general.no_context=!event_target_checked(&e))/></label>
    <button class="pill" on:click=move |_|u.go(5)>"Память на устройстве"</button></div></div>
    <div hidden=move||cat.get()!=3><Characters/></div>
    <div hidden=move||cat.get()!=VOICE_CATEGORY><VoiceSettings/></div>
    <div class="card glass" hidden=move||cat.get()!=4><h3>"Виджеты рабочего стола"</h3><button class="pill" on:click=move |_|u.go(1)>"Открыть рабочий стол"</button>
    <button class="pill" on:click=move |_|cat.set(3)>"Настроить компаньона"</button></div>
    <div class="card glass" hidden=move||cat.get()!=6><h3>"Данные на устройстве"</h3><p>"История хранится на этом ПК. Для прогноза по геолокации округлённые координаты передаются Open-Meteo и BigDataCloud. В виджете погоды можно указать город вручную."</p><button class="pill" on:click=move |_|u.go(5)>"Открыть память"</button></div>
    <updates::UpdateCard/>
    <div class="row" hidden=move||cat.get()==5 || !changed.get()>
        <button id="save-preferences" class="primary" disabled=move||u.saving.get() || !changed.get()
            on:click=move |_|u.save()>"Сохранить"</button>
    </div>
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

#[component]
fn VoiceSettings() -> impl IntoView {
    let u = ui();
    let prefs = u.prefs;
    let ready = sig::<bool>();
    let downloading = sig::<bool>();
    let voice = move || prefs.with(|p| p.general.voice.clone());
    let custom = sig::<Vec<String>>();
    let refresh = move || spawn_local(async move {
        if let Ok(files) = work::<Vec<String>>(op("voice_list")).await {
            if custom.with_untracked(|old| *old != files) { custom.set(files); }
        }
    });
    Effect::new(move |_| if u.tab.get()==4 && u.category.get()==VOICE_CATEGORY {refresh()});
    set_interval(move || {
        if u.tab.get_untracked()==4 && u.category.get_untracked()==VOICE_CATEGORY {refresh()}
    }, Duration::from_secs(3));
    let import = move |_| spawn_local(async move {
        match work::<Option<String>>(op("voice_import")).await {
            Ok(Some(file)) => {
                refresh();
                prefs.update(|p|p.general.voice.speaker=format!("custom:{file}"));
                notify("Голос добавлен. Нажмите «Сохранить», чтобы использовать его в чате.".into());
            }
            Ok(None) => {}
            Err(e) => notify(e),
        }
    });
    spawn_local(async move {
        match work::<bool>(op("voice_installed")).await {
            Ok(value) => ready.set(value),
            Err(error) => notify(error),
        }
    });
    let download = move |_| {
        downloading.set(true);
        spawn_local(async move {
            match work::<bool>(op("voice_install")).await {
                Ok(value) => { ready.set(value); notify("Голоса Supertonic 3 готовы".into()) }
                Err(error) => notify(error),
            }
            downloading.set(false);
        })
    };
    view! {
        <div class="glass card" id="voice">
        <h3>"Синтез речи (TTS)"</h3>
        <p>"Supertonic 3 · ONNX · "{move||if ready.get(){"Установлено"}else{"Нужна загрузка"}}</p>
        <div hidden=ready>
            <p>"Модель и десять голосов займут около 430 МБ. После загрузки озвучка работает на этом компьютере без интернета."</p>
            <button class="pill" disabled=downloading on:click=download>{move||if downloading.get(){"Загрузка и проверка…"}else{"Скачать Supertonic 3"}}</button>
        </div>
        <label class="row">"Озвучивать ответы по мере появления"
        <input type="checkbox" disabled=move||u.saving.get()||u.saved_prefs.with(Option::is_none)||(!ready.get()&&!voice().enabled)
            prop:checked=move||voice().enabled on:click=move|e|{e.prevent_default();u.toggle_voice()}/></label>
        <div hidden=move||!ready.get()>
            <label class="row">"Голос"
                <select prop:value=move||{custom.track();voice().speaker} on:change=move|e|prefs.update(|p|p.general.voice.speaker=event_target_value(&e))>
                {Voice::SPEAKERS.into_iter().map(|name|view!{<option value=name>{name}</option>}).collect_view()}
                {move||custom.get().into_iter().map(|file|{
                    let id=format!("custom:{file}");
                    let label=file.rsplit_once('.').map_or(file.as_str(), |(name,_)|name).to_owned();
                    view!{<option value=id.clone() prop:selected=move||voice().speaker==id>{label}</option>}
                }).collect_view()}
                </select>
            </label>
            <div class="row"><button class="pill" on:click=import>"Импортировать голос"</button>
                <button class="pill" on:click=move |_|u.run(op("voice_folder"))>"Открыть папку"</button></div>
            <label class="row">"Скорость"
                <span><input type="range" min="70" max="140" step="5" prop:value=move||voice().speed.to_string()
                on:input=move|e|prefs.update(|p|p.general.voice.speed=event_target_value(&e).parse().unwrap_or(100))/>
                <output>{move||format!("{} %",voice().speed)}</output></span>
            </label>
            <label class="row">"Громкость"
                <span><input type="range" min="0" max="100" prop:value=move||voice().volume.to_string()
                on:input=move|e|prefs.update(|p|p.general.voice.volume=event_target_value(&e).parse().unwrap_or(80))/>
                <output>{move||format!("{} %",voice().volume)}</output></span>
            </label>
            <label class="row">"Синхронизировать губы с речью"
                <input type="checkbox" prop:checked=move||voice().lips on:change=move|e|prefs.update(|p|p.general.voice.lips=event_target_checked(&e))/>
            </label>
            <div class="row">
                <button class="pill" on:click=move |_|u.run(Input{prefs:Some(prefs.get_untracked()),..op("voice_preview")})>"Прослушать"</button>
                <button class="pill" on:click=move |_|u.run(op("voice_stop"))>"Остановить"</button>
            </div>
        </div>
        </div>
    }
}
