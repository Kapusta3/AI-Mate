#![recursion_limit = "512"]
use leptos::prelude::*;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use mate_contracts as api;
use api::*;
mod chat;
mod reply;
#[path = "../../../modules/widgets/ui/desk.rs"]
mod desk;
mod panels;
mod updates;
mod general;
mod tools;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = window, js_name = showNotice)]
    fn notify(message: String);
    #[wasm_bindgen(js_namespace=window,js_name=mateGet)]
    fn local(key:&str)->String;
    #[wasm_bindgen(js_namespace=window,js_name=mateSet)]
    fn remember(key:&str,value:&str);
    #[wasm_bindgen(js_namespace=window,js_name=clockText)]
    fn clock_text()->String;
    #[wasm_bindgen(js_namespace=window,js_name=firstDay)]
    fn first_day()->u32;
    #[wasm_bindgen(js_namespace=window,js_name=mateDialog)]
    async fn mate_dialog(title:&str, value:&str, mode:&str)->JsValue;
    #[wasm_bindgen(js_namespace=window,js_name=loadWidgets)]
    async fn load_widgets()->JsValue;
    #[wasm_bindgen(js_namespace=window,js_name=createWidget)]
    fn create_widget();
    #[wasm_bindgen(js_namespace=window,js_name=preloadChart)]
    fn preload_chart(pair:&str, refresh:bool);
    #[wasm_bindgen(catch,js_namespace=["window","__TAURI__","core"])]
    async fn invoke(command: &str, args: JsValue) -> Result<JsValue, JsValue>;
}
async fn call<T: serde::de::DeserializeOwned>(cmd: &str, input: Input) -> Result<T, String> {
    #[derive(serde::Serialize)]
    struct Args<'a> {
        input: &'a Input,
        id: i64,
        config: &'a Config,
    }
    let args = serde::Serialize::serialize(
        &Args {
            input: &input,
            id: input.id,
            config: &input.config,
        },
        &serde_wasm_bindgen::Serializer::new().serialize_maps_as_objects(true),
    )
    .map_err(|e| e.to_string())?;
    let data = invoke(cmd, args)
        .await
        .map_err(|e| e.as_string().unwrap_or("Ошибка связи".into()))?;
    serde_wasm_bindgen::from_value(data).map_err(|e| e.to_string())
}
fn op(name: &str) -> Input {
    Input {
        op: name.into(),
        ..Default::default()
    }
}
async fn work<T: serde::de::DeserializeOwned>(a: Input) -> Result<T, String> {
    call("workspace", a).await
}
type Sig<T> = RwSignal<T>;
const VOICE_CATEGORY: usize = 7;
#[derive(Clone, Copy)]
struct Ui {
    updates: updates::Updates,
    toggle_actor: Sig<usize>,
    category: Sig<usize>,
    tab: Sig<usize>,
    prefs: Sig<Prefs>,
    saved_prefs: Sig<Option<Prefs>>,
    saving: Sig<bool>,
    options: Sig<Options>,
    model_changed: Sig<Option<String>>,
    cfg: Sig<Config>,
    models: Sig<Vec<(String, Vec<String>)>>,
    busy: Sig<bool>,
    chats: Sig<Vec<(i64, String, i64, usize)>>,
    page: Sig<Page>,
    draft: Sig<String>,
    scene: Sig<SceneInfo>,
    dots: Sig<bool>,
    wide: Sig<bool>,
    pending: Sig<bool>,
    approval:Sig<Option<Activity>>,
    approval_mode: Sig<catalog::ApprovalMode>,
    board: Sig<Option<desk::Board>>,
    board_action:Sig<Option<(String,BoardAction)>>,
    schedule:Sig<Option<(String,i64,Option<String>)>>,
}
impl Ui {
    fn set_page(self, mut page: Page) {
        remember("activeChat", &page.id.to_string());
        self.approval_mode.set(page.approval_mode);
        // History edits should leave the rendered conversation and its scroll position intact.
        self.chats.set(std::mem::take(&mut page.chats));
        self.page.set(page);
    }
    fn run(self, a: Input) {
        spawn_local(async move {
            match work::<bool>(a).await {
                Err(e) => notify(e),
                Ok(_) => {}
            }
        })
    }
    fn toggle_voice(self) {
        if self.saving.get_untracked() || self.saved_prefs.with_untracked(Option::is_none) {
            return;
        }
        self.saving.set(true);
        spawn_local(async move {
            match work::<Option<bool>>(op("voice_toggle")).await {
                Ok(Some(enabled)) => {
                    // Keep unrelated edits in the settings form unsaved.
                    self.saved_prefs.update(|saved| {
                        if let Some(p) = saved { p.general.voice.enabled = enabled; }
                    });
                    self.prefs.update(|p| p.general.voice.enabled = enabled);
                }
                Ok(None) => {
                    self.category.set(VOICE_CATEGORY);
                    self.go(4);
                    notify("Сначала скачайте Supertonic 3".into());
                }
                Err(e) => notify(e),
            }
            self.saving.set(false);
        });
    }
    fn save(self) {
        let submitted = self.prefs.get_untracked();
        if self.saving.get_untracked() || self.saved_prefs.with_untracked(|p| p.as_ref() == Some(&submitted)) {
            return;
        }
        self.saving.set(true);
        spawn_local(async move {
            match work::<Prefs>(Input {
                prefs: Some(submitted.clone()),
                ..op("prefs")
            })
            .await
            {
                Ok(p) => {
                    // Keep edits made while the save was in flight.
                    if self.prefs.with_untracked(|current| *current == submitted) {
                        self.prefs.set(p.clone());
                    }
                    self.saved_prefs.set(Some(p));
                    notify("Настройки сохранены".into())
                }
                Err(e) => notify(e),
            }
            self.saving.set(false);
        })
    }
    fn chrome(self, action: &'static str) {
        spawn_local(async move {
            if let Err(e) = call::<()>("chrome", op(action)).await {
                if action == "dots" {
                    self.dots.set(false);
                }
                notify(e)
            }
        });
    }
    fn ai_settings(self) { self.category.set(2); self.go(4) }
    fn go(self, i: usize) {
        let dots = i == 8;
        if dots != self.dots.get_untracked() {
            self.chrome(if dots { "dots" } else { "leave" });
            self.dots.set(dots);
        }
        self.tab.set(if dots { 0 } else { i });
    }
    fn connect(self, check: bool) {
        self.connect_config(self.cfg.get_untracked(), check);
    }

    fn connect_config(self, config: Config, check: bool) {
        let Ui {
            cfg,
            models,
            busy,
            options,
            ..
        } = self;
        busy.set(true);

        let args = Input {
            config,
            ..Default::default()
        };
        spawn_local(async move {
            if check {
                match call::<Vec<(String, Vec<String>)>>("models", args).await {
                    Ok(v) => {
                        notify(format!("Подключено · моделей в каталоге: {}", v.len()));
                        models.set(v)
                    }
                    Err(e) => notify(e),
                }
            } else {
                match call::<Options>("apply", args).await {
                    Ok(o) => {
                        if options.with_untracked(|old| old.active.model != o.active.model) {
                            self.model_changed.set(Some(o.active.model.clone()));
                        }
                        if o.active.is_alma() { notify("Alma AI подключена.".into()) }
                        cfg.set(o.active.clone());
                        options.set(o);
                    }
                    Err(e) => {
                        if cfg.with_untracked(Config::is_alma) {
                            cfg.update(|c| c.key.clear());
                        } else {
                            cfg.set(options.get_untracked().active);
                            models.set(vec![]);
                        }
                        notify(e)
                    }
                }
            }
            busy.set(false)
        })
    }
}
// Standalone preview and browser tests provide all modules by default.
fn has_module(name: &str) -> bool {
    js_sys::Reflect::get(&window(), &"__MATE_MODULES__".into())
        .and_then(|modules| js_sys::Reflect::get(&modules, &name.into()))
        .ok().and_then(|v| v.as_bool()).unwrap_or(true)
}

fn ui() -> Ui {
    expect_context::<Ui>()
}
fn sig<T: Default + Send + Sync + 'static>() -> Sig<T> {
    RwSignal::new(T::default())
}
const TABS: [(&str, &str); 8] = [
    ("", "Главная"),
    ("", "Рабочий стол"),
    ("", "Персонажи"),
    ("", "Подключения"),
    ("", "Настройки"),
    ("", "Память"),
    ("", "Инструменты"),
    ("", "Сценарии"),
];
#[component]
fn App() -> impl IntoView {
    let wide = sig::<bool>();
    let resize = move || {
        let expanded = window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or_default() >= 1280.;
        if expanded != wide.get_untracked() {
            wide.set(expanded);
        }
    };
    resize();
    let listener = window_event_listener(leptos::ev::resize, move |_| resize());
    on_cleanup(move || listener.remove());
    let u = Ui {
        updates: updates::Updates::start(),
        toggle_actor:sig(),category: sig(),
        tab: sig(),
        prefs: sig(),
        saved_prefs: sig(),
        saving: sig(),
        options: sig(),
        model_changed: sig(),
        cfg: sig(),
        models: sig(),
        busy: sig(),
        chats: sig(),
        page: sig(),
        draft: sig(),
        scene: sig(),
        dots: sig(),
        wide,
        pending: sig(),approval:sig(),approval_mode:sig(),board:sig(),board_action:sig(),schedule:sig(),
    };
    provide_context(u);
    let Ui {
        tab,
        prefs,
        options,
        cfg,
        scene,
        busy,
        ..
    } = u;
    busy.set(true);
    spawn_local(async move {
        match work::<Prefs>(op("prefs")).await {
            Ok(p) => {
                u.saved_prefs.set(Some(p.clone()));
                prefs.set(p);
            }
            Err(e) => notify(e),
        }
        match call::<Options>("settings", Input::default()).await {
            Ok(o) => {
                cfg.set(o.active.clone());
                options.set(o)
            }
            Err(e) => {
                u.ai_settings();
                notify(e)
            }
        }
        let id = local("activeChat").parse::<i64>().unwrap_or_default();
        let mut initial = call::<Page>("open_chat", Input { id, ..Default::default() }).await;
        if id != 0 && initial.is_err() {
            initial = call("open_chat", Input::default()).await;
        }
        match initial {
            Ok(p) => {
                u.draft.set(p.draft.clone());
                u.set_page(p);
            }
            Err(e) => notify(e),
        }
        busy.set(false);
    });
    Effect::new(move||{
        let g=prefs.get().general;
        remember("week",&g.week);
    });
    let more = sig::<bool>();
    let dots = u.dots;
    let speaking = move || prefs.with(|p| p.general.voice.enabled);
    view! {
       <div class="wall"></div><img id="wall-photo" hidden alt=""/>
       <header>
    <div class="dragbar"></div>

    <div class="window-buttons">
    <button title="Свернуть" on:click=move |_|u.chrome("min")><i>""</i></button>
    <button title="Развернуть или восстановить" on:click=move |_|u.chrome("size")><i>""</i></button>
    <button title="Закрыть" on:click=move |_|u.chrome("close")><i>""</i></button>
    </div>
    <nav class="glass">{[0usize,1,7,4].into_iter().filter(|i|*i!=1 || has_module("widgets")).map(|i|(i,TABS[i])).map(|(i,(glyph,name))|view!{
       <button title=name class:active=move||tab.get()==i on:click=move |_|{more.set(false);u.go(i)}><i>{glyph}</i><span>{name}</span></button>
       }).collect_view()}</nav>
       <div class="extras glass" hidden=dots><button hidden=move||tab.get()!=1 title="Виджеты" id="widgets-toggle"><i>""</i></button><button title="Ещё" on:click=move |_|{more.update(|v|*v=!*v)}><i>""</i></button></div>
       <div class="menu glass" hidden=move||!more.get()>{TABS.into_iter().enumerate().filter(|(i,_)|matches!(i,5|6)).map(|(i,(g,n))|view!{
       <button on:click=move |_|{u.go(i);more.set(false)}><i>{g}</i>{n}</button>
       }).collect_view()}</div></header>
       <main>
       <div class="dotbar" hidden=move||!dots.get()><button on:click=move |_|u.go(0)>"‹ Чат AI Mate"</button><strong>{move||prefs.with(|p|format!("{} · Dots",p.name))}</strong><button title="Обновить Dots" on:click=move |_|u.chrome("reload")><i>""</i></button></div>
       <chat::Chat/>
       {has_module("widgets").then(|| view!{<desk::Desktop/>})}


       <panels::Settings/>
       <panels::Extra/>
       </main>
       <tools::Approval/>
       <footer><span>"AI Mate"</span><div class="glass">
       <button title="Настройки модели" class:lit=move||options.with(|o|!o.active.name.is_empty()) on:click=move |_|u.ai_settings()><i>""</i>"ИИ"</button>
       <button title="Включить или отключить компаньона" class:lit=move||scene.with(|s|s.visible) on:click=move |_|u.toggle_actor.update(|n|*n+=1)><i>""</i>"Персонаж"</button>
       <button class:lit=speaking aria-pressed=move||speaking().to_string()
           title=move||if speaking(){"Выключить озвучку ответов"}else{"Включить озвучку ответов"}
           disabled=move||u.saving.get()||u.saved_prefs.with(Option::is_none)
           on:click=move |_|u.toggle_voice()><i>""</i>"TTS"</button>
       </div><button title="Обновления" on:click=move |_|{u.category.set(5);u.go(4)}>{move||u.updates.footer()}</button></footer>
       }
}
fn main() {
    leptos::mount::mount_to_body(App);
}
