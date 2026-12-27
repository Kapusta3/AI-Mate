#![recursion_limit = "512"]
use leptos::prelude::*;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
#[path = "../../src/api.rs"]
mod api;
use api::*;
mod chat;
mod desk;
mod panels;
mod general;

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
    #[wasm_bindgen(js_namespace=window,js_name=choosePair)]
    async fn choose_pair(current:&str,codes:&str)->JsValue;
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
#[derive(Clone, Copy)]
struct Ui {
    toggle_actor: Sig<usize>,
    category: Sig<usize>,
    tab: Sig<usize>,
    prefs: Sig<Prefs>,
    options: Sig<Options>,
    cfg: Sig<Config>,
    models: Sig<Vec<(String, Vec<String>)>>,
    busy: Sig<bool>,
    page: Sig<Page>,
    draft: Sig<String>,
    scene: Sig<SceneInfo>,
    dots: Sig<bool>,
    history: Sig<bool>,
    wide: Sig<bool>,
    pending: Sig<bool>,
}
impl Ui {
    fn run(self, a: Input) {
        spawn_local(async move {
            match work::<bool>(a).await {
                Err(e) => notify(e),
                Ok(_) => {}
            }
        })
    }
    fn save(self) {
        let p = self.prefs.get_untracked();
        spawn_local(async move {
            match work::<Prefs>(Input {
                prefs: Some(p),
                ..op("prefs")
            })
            .await
            {
                Ok(p) => {
                    self.prefs.set(p);
                    notify("Настройки сохранены".into())
                }
                Err(e) => notify(e),
            }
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
        if !self.wide.get_untracked() { self.history.set(false); }

        self.tab.set(if dots { 0 } else { i });
    }
    fn connect(self, check: bool) {
        let Ui {
            cfg,
            models,
            busy,
            options,
            ..
        } = self;
        busy.set(true);

        let args = Input {
            config: cfg.get_untracked(),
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
                        cfg.set(o.active.clone());
                        options.set(o);
                        self.go(0)
                    }
                    Err(e) => notify(e),
                }
            }
            busy.set(false)
        })
    }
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
    let history = sig::<bool>();
    let resize = move || {
        let expanded = window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or_default() >= 1280.;
        if expanded != wide.get_untracked() {
            wide.set(expanded);
            history.set(expanded);
        }
    };
    resize();
    let listener = window_event_listener(leptos::ev::resize, move |_| resize());
    on_cleanup(move || listener.remove());
    let u = Ui {
        toggle_actor:sig(),category: sig(),
        tab: sig(),
        prefs: sig(),
        options: sig(),
        cfg: sig(),
        models: sig(),
        busy: sig(),
        page: sig(),
        draft: sig(),
        scene: sig(),
        dots: sig(),
        history, wide,
        pending: sig(),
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
            Ok(p) => prefs.set(p),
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
        match call::<Page>("open_chat", Input::default()).await {
            Ok(p) => u.page.set(p),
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
    view! {
       <div class="wall"></div><img id="wall-photo" hidden alt=""/>
       <header>
    <div class="dragbar" on:mousedown=move |e|{if e.button()==0{if e.detail()==2{u.chrome("size")}else{u.chrome("drag")}}}></div>

    <div class="window-buttons">
    <button title="Свернуть" on:click=move |_|u.chrome("min")><i>""</i></button>
    <button title="Развернуть или восстановить" on:click=move |_|u.chrome("size")><i>""</i></button>
    <button title="Закрыть" on:click=move |_|u.chrome("close")><i>""</i></button>
    </div>
    <nav class="glass">{[0usize,1,7,4].into_iter().map(|i|(i,TABS[i])).map(|(i,(glyph,name))|view!{
       <button title=name class:active=move||tab.get()==i on:click=move |_|{more.set(false);u.go(i)}><i>{glyph}</i><span>{name}</span></button>
       }).collect_view()}</nav>
       <div class="extras glass" hidden=dots><button hidden=move||tab.get()!=1 title="Виджеты" id="widgets-toggle"><i>""</i></button><button title="Ещё" on:click=move |_|{more.update(|v|*v=!*v)}><i>""</i></button></div>
       <div class="menu glass" hidden=move||!more.get()>{TABS.into_iter().enumerate().filter(|(i,_)|matches!(i,5|6)).map(|(i,(g,n))|view!{
       <button on:click=move |_|{u.go(i);more.set(false)}><i>{g}</i>{n}</button>
       }).collect_view()}</div></header>
       <main>
       <div class="dotbar" hidden=move||!dots.get()><button on:click=move |_|u.go(0)>"‹ Чат AI Mate"</button><strong>{move||prefs.with(|p|format!("{} · Dots",p.name))}</strong><button title="Обновить Dots" on:click=move |_|u.chrome("reload")><i>""</i></button></div>
       <chat::Chat/>
       <desk::Desktop/>


       <panels::Settings/>
       <panels::Extra/>
       </main>
       <footer><span>"AI Mate"</span><div class="glass">
       <button title="Настройки модели" class:lit=move||options.with(|o|!o.active.name.is_empty()) on:click=move |_|u.ai_settings()><i>""</i>"ИИ"</button>
       <button title="Включить или отключить компаньона" class:lit=move||scene.with(|s|s.visible) on:click=move |_|u.toggle_actor.update(|n|*n+=1)><i>""</i>"Персонаж"</button>
       </div><span>"v"{env!("CARGO_PKG_VERSION")}</span></footer>
       }
}
fn main() {
    leptos::mount::mount_to_body(App);
}
