use super::*;
#[path = "instruments.rs"]
mod instruments;
#[path = "mail.rs"]
mod mail;
#[path = "widgets.rs"]
mod widgets;
use js_sys::Date;
use serde_json::Value;
const BUILTINS: [(&str, &str); 12] = [
    ("Заметки", ""),
    ("Мои задачи", ""),
    ("Сегодня", ""),
    ("Напоминания", ""),
    ("Погода", ""),
    ("Курс", ""),
    ("Компьютер", ""),
    ("Курс", ""),
    ("Музыка", ""),
    ("Часы", ""),
    ("Почта", ""),
    ("Оптимизация", ""),
];
const SETTINGS: usize = usize::MAX;
type Extension = (String, String, String);
type Catalog = std::collections::BTreeMap<usize, Extension>;

fn register(d: &mut Data, extra: Vec<Extension>) -> Catalog {
    let mut catalog: Catalog = BUILTINS
        .iter()
        .enumerate()
        .map(|(i, &(name, icon))| (i, (String::new(), name.into(), icon.into())))
        .collect();
    let layout = &mut d.layout;
    let n = BUILTINS.len();
    if layout.tiles.len() < n {
        *layout = Layout::default()
    }
    layout.extensions.truncate(layout.tiles.len() - n);
    layout.tiles.truncate(n + layout.extensions.len());
    layout.more.resize(layout.tiles.len() - 7, true);
    let mut extra = extra;
    extra.sort_by(|a, b| a.0.cmp(&b.0));
    for (id, name, icon) in extra {
        let i = if let Some(i) = layout.extensions.iter().position(|v| v == &id) {
            n + i
        } else {
            if layout.tiles.len() >= 1024 {
                continue;
            }
            layout.extensions.push(id.clone());
            layout.tiles.push([0, 0, 4, 2]);
            layout.more.push(true);
            layout.tiles.len() - 1
        };
        catalog.insert(i, (id, name, icon));
    }
    for i in n..layout.tiles.len() {
        if !catalog.contains_key(&i) {
            layout.more[i - 7] = true
        }
    }
    catalog
}
fn rate(rates: &Value, pair: &[String; 2]) -> Option<f64> {
    let read = |code: &String| {
        rates[code]
            .as_str()?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
    };
    let value = read(&pair[1])? / read(&pair[0])?;
    value.is_finite().then_some(value)
}
fn hidden(d: &Data, i: usize) -> bool {
    if i < 7 {
        d.hidden[i]
    } else {
        d.layout.more[i - 7]
    }
}
fn pinned(i: usize) -> bool {
    local(&format!("desktopPin{i}")) == "1"
}
fn toggle(d: &mut Data, i: usize) {
    if hidden(d, i) && !valid(d, i, d.layout.tiles[i]) {
        let [_, _, w, h] = d.layout.tiles[i];
        // A free rectangle can start at the top or just below another tile.
        let mut rows = vec![0];
        for (j, &[_, y, _, height]) in d.layout.tiles.iter().enumerate() {
            if !hidden(d, j) {
                rows.push(y + height);
            }
        }
        rows.sort_unstable();
        let slot = rows
            .into_iter()
            .flat_map(|y| (0..=12 - w).map(move |x| [x, y, w, h]))
            .find(|&r| valid(d, i, r));
        if let Some(r) = slot {
            d.layout.tiles[i] = r;
        }
    }
    if i < 7 {
        d.hidden[i] = !d.hidden[i]
    } else {
        d.layout.more[i - 7] = !d.layout.more[i - 7]
    }
}
fn stamp(t: i64) -> String {
    let d = Date::new(&JsValue::from_f64(t as f64 * 1000.));
    format!(
        "{}-{:02}-{:02}T{:02}:{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes()
    )
}
fn now() -> i64 {
    (Date::now() / 1000.) as i64
}
fn remove(d: &mut Data, i: usize, j: usize) {
    match i {
        0 => {
            d.notes.remove(j);
        }
        1 => {
            d.tasks.remove(j);
            d.groups.remove(j);
        }
        2 => {
            d.events.remove(j);
        }
        3 => {
            d.alarms.remove(j);
            d.daily.remove(j);
            d.off.remove(j);
        }
        9 => {
            d.timers.remove(j);
        }
        _ => {}
    }
}
fn valid(d: &Data, i: usize, r: [i32; 4]) -> bool {
    let [x, y, w, h] = r;
    x >= 0
        && y >= 0
        && x + w <= 12
        && (2..=12).contains(&w)
        && (2..=10).contains(&h)
        && !d.layout.tiles.iter().enumerate().any(|(j, &[a, b, c, e])| {
            i != j && !hidden(d, j) && x < a + c && a < x + w && y < b + e && b < y + h
        })
}
#[derive(Clone, Copy)]
pub(super) struct Board {
    save_notice: Sig<Option<&'static str>>,
    schedule_ack:Sig<Option<String>>,
    data: Sig<Data>,
    catalog: Sig<Catalog>,
    feed: Sig<[String; BUILTINS.len()]>,
    cover: Sig<String>,
    sampling: Sig<bool>,
    dirty: Sig<bool>,
    saving: Sig<bool>,
    stats: Sig<Value>,
    samples: Sig<Vec<Value>>,
    analog: Sig<bool>,
    playing: Sig<bool>,
    forecast: Sig<Value>,
    rates: Sig<Value>,
    tick: Sig<i64>,
    list: Sig<usize>,
}
impl Board {
    pub(super) fn task_lists(self) -> Vec<String> {
        std::iter::once("Мои задачи".to_owned())
            .chain(self.data.with(|d| d.lists.clone()))
            .collect()
    }
    pub(super) fn save_reply(self, text: String, list: Option<usize>) {
        self.save_notice.set(Some(if list.is_some() {
            "Задача добавлена"
        } else {
            "Ответ сохранён в заметках"
        }));
        self.change(|d| match list {
            Some(i) => {
                d.tasks.push((text, false));
                d.groups.push(i);
            }
            None => d.notes.push(text),
        });
    }
    fn title(self, i: usize) -> String {
        if matches!(i, 5 | 7) {
            return self
                .data
                .with(|d| d.layout.pairs[usize::from(i == 7)].join(" / "));
        }
        self.catalog.with(|m| {
            m.get(&i)
                .map(|v| v.1.clone())
                .unwrap_or_else(|| "Настройка виджетов".into())
        })
    }
    fn icon(self, i: usize) -> String {
        self.catalog
            .with(|m| m.get(&i).map(|v| v.2.clone()).unwrap_or_else(|| "".into()))
    }
    fn key(self, i: usize) -> String {
        self.catalog.with_untracked(|m| m[&i].0.clone())
    }
    fn change(self, f: impl FnOnce(&mut Data)) {
        self.data.update(f);
        self.save();
    }
    fn save(self) {
        // Serialize saves. A slow previous request must not overwrite newer settings.
        self.dirty.set(true);
        if self.saving.get_untracked() {
            return;
        }
        self.saving.set(true);
        spawn_local(async move {
            while self.dirty.get_untracked() {
                self.dirty.set(false);
                let board = Some(self.data.get_untracked());
                let mut ack=None;
                self.schedule_ack.update(|id|ack=id.take());
                let mut notice = None;
                self.save_notice.update(|value| notice = value.take());
                let saved=work::<bool>(Input {board,..op("desk")}).await;
                if let Some(id)=ack{tools::decide(id,saved.is_ok())}
                match saved {
                    Err(e) => notify(e),
                    Ok(_) => if let Some(message) = notice { notify(message.into()) },
                }
            }
            self.saving.set(false)
        })
    }
    fn read(self, i: usize, cmd: &str) {
        if i == 6 {
            if self.sampling.get_untracked() {
                return;
            }
            self.sampling.set(true)
        }
        let manual = !cmd.is_empty();
        if matches!(i, 5 | 7) {
            let pairs = self.data.with_untracked(|d| d.layout.pairs.clone());
            for pair in pairs {
                preload_chart(&pair.join("-"), manual);
            }
        }
        let mut a = op(match i {
            4 => "weather",
            5 | 7 => "rates",
            6 => "system",
            8 => "media",
            11 => "temp",
            _ => return,
        });
        a.text = if i == 4 {
            a.id = self.data.with_untracked(|d| d.city_id);
            self.data.with_untracked(|d| d.city.clone())
        } else {
            cmd.into()
        };
        let location = (a.id, a.text.clone());
        if i == 4 && !manual {
            if let Ok((city, t, v)) =
                serde_json::from_str::<((i64, String), i64, Value)>(&local("weatherCacheV3"))
            {
                if city == location && (0..3600).contains(&(now() - t)) {
                    self.forecast.set(v);
                    if now() - t < 600 {
                        return;
                    }
                }
            }
        }
        spawn_local(async move {
            let result = work::<Value>(a).await;
            if i == 6 {
                self.sampling.set(false)
            }
            if i == 4
                && self
                    .data
                    .with_untracked(|d| location.0 != d.city_id || location.1 != d.city)
            {
                return;
            }
            match result {
                Ok(v) if i == 4 => {
                    if let Ok(cache) = serde_json::to_string(&(location, now(), &v)) {
                        remember("weatherCacheV3", &cache)
                    }
                    self.forecast.set(v)
                }
                Ok(v) if matches!(i, 5 | 7) => {
                    let t = now();
                    let entries = self.data.with_untracked(|d| {
                        d.layout
                            .pairs
                            .iter()
                            .filter_map(|pair| {
                                let key = pair.join("-");
                                if d.quotes
                                    .get(&key)
                                    .and_then(|q| q.last())
                                    .is_some_and(|p| p.0 > t - 3600)
                                {
                                    return None;
                                }
                                Some((key, rate(&v, pair)?))
                            })
                            .collect::<Vec<_>>()
                    });
                    if !entries.is_empty() {
                        self.change(|d| {
                            for (key, value) in entries {
                                let q = d.quotes.entry(key).or_default();
                                q.retain(|p| p.0 > t - 91 * 86400);
                                q.push((t, value))
                            }
                        })
                    }
                    self.feed.update(|f| f[i].clear());
                    self.rates.set(v)
                }
                Ok(v) if i == 6 => {
                    self.samples.update(|log| {
                        if log.len() >= 40 {
                            log.remove(0);
                        }
                        log.push(v.clone());
                    });
                    self.stats.set(v)
                }
                Ok(v) if i == 8 => {
                    self.playing.set(v["playing"].as_bool().unwrap_or_default());
                    if let Some(track) = v["name"].as_str().filter(|s| !s.trim().is_empty()) {
                        if self.data.with_untracked(|d| {
                            d.recent_tracks.first().map(String::as_str) != Some(track)
                        }) {
                            self.change(|d| {
                                d.recent_tracks.retain(|t| t != track);
                                d.recent_tracks.insert(0, track.to_owned());
                                d.recent_tracks.truncate(20)
                            })
                        }
                    }
                    self.cover
                        .set(v["cover"].as_str().unwrap_or_default().into());
                    self.feed
                        .update(|f| f[i] = v["name"].as_str().unwrap_or_default().into())
                }
                Ok(v) => self
                    .feed
                    .update(|f| f[i] = v.as_str().unwrap_or_default().into()),
                Err(e) => {
                    if matches!(i, 5 | 7) {
                        self.rates.set(Value::Null)
                    }
                    if i == 8 {
                        self.cover.set(String::new());
                        self.playing.set(false)
                    }
                    if i == 4 {
                        self.forecast.set(Value::String(e.clone()))
                    }
                    if manual
                        || (self.feed.with_untracked(|f| f[i] != e) && e != "Нет активного плеера")
                    {
                        notify(e.clone());
                    }
                    self.feed.update(|f| f[i] = e)
                }
            }
        })
    }
    fn text(self, i: usize) -> String {
        let d = self.data.get();
        match i {
            0 => d
                .notes
                .last()
                .cloned()
                .unwrap_or_else(|| "Чистый лист. Добавь первую заметку — я запомню.".into()),
            1 => d
                .tasks
                .iter()
                .enumerate()
                .filter(|(j, _)| d.groups[*j] == self.list.get())
                .map(|(_, t)| format!("{} {}", if t.1 { "✓" } else { "□" }, t.0))
                .collect::<Vec<_>>()
                .join("\n"),
            2 => d
                .events
                .iter()
                .filter(|t| t.0 == stamp(now())[..10])
                .map(|t| t.1.clone())
                .collect::<Vec<_>>()
                .join("\n"),
            3 => d
                .alarms
                .iter()
                .enumerate()
                .filter(|(j, _)| !d.off[*j])
                .map(|(_, t)| format!("{}  {}", stamp(t.0).replace('T', " "), t.1))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => self.feed.with(|f| f[i].clone()),
        }
    }
}
#[component]
pub fn Desktop() -> impl IntoView {
    let u = ui();
    let tab = u.tab;
    let b = Board {
        save_notice:sig(),
        schedule_ack:sig(),
        data: sig(),
        catalog: sig(),
        feed: sig(),
        cover: sig(),
        sampling: sig(),
        dirty: sig(),
        saving: sig(),
        stats: sig(),
        samples: sig(),
        analog: RwSignal::new(local("clockStyle") == "analog"),
        playing: sig(),
        forecast: sig(),
        rates: sig(),
        tick: RwSignal::new(now()),
        list: sig(),
    };
    let data = b.data;
    let loaded = sig::<bool>();
    Effect::new(move|_|{
        if let Some((id,cmd))=u.board_action.get(){
            u.board_action.set(None);
            let mut next=data.get_untracked();
            if !loaded.get_untracked() || !next.apply_action(cmd){tools::decide(id,false);return}
            b.schedule_ack.set(Some(id));
            data.set(next);
            b.save();
        }
        if let Some((id,at,label))=u.schedule.get(){
            u.schedule.set(None);
            if !loaded.get_untracked(){tools::decide(id,false);return}
            b.schedule_ack.set(Some(id));
            b.change(|d|if let Some(text)=label{
                d.alarms.push((at,text));d.daily.push(false);d.off.push(false);
            }else{d.timers.push(at)});
        }
    });
    let edit = sig::<bool>();
    let catalog = sig::<bool>();
    let windows = RwSignal::new(true);
    Effect::new(move |_| catalog.set(u.wide.get()));
    let creating = sig::<bool>();
    let opened = sig::<Option<usize>>();
    let text = sig::<String>();
    let date = RwSignal::new(stamp(now() + 3600));
    let daily = sig::<bool>();
    let index = sig::<Option<usize>>();
    let grid = NodeRef::<leptos::html::Div>::new();
    let toggle_widget = move |i: usize| {
        b.change(|d| toggle(d, i));
        if data.with_untracked(|d| hidden(d, i)) {
            return;
        }
        if !u.wide.get_untracked() {
            catalog.set(false);
        }
        opened.set(None);
        b.read(i, "");
        request_animation_frame(move || {
            if let Some(grid) = grid.get_untracked() {
                if let Ok(Some(tile)) = grid.query_selector(&format!("[data-widget='{i}']")) {
                    let options = web_sys::ScrollIntoViewOptions::new();
                    options.set_block(web_sys::ScrollLogicalPosition::Nearest);
                    tile.scroll_into_view_with_scroll_into_view_options(&options);
                }
            }
        });
    };
    spawn_local(async move {
        match work::<Data>(op("desk")).await {
            Ok(mut d) => {
                d.groups.resize(d.tasks.len(), 0);
                d.daily.resize(d.alarms.len(), false);
                d.off.resize(d.alarms.len(), false);
                let files = load_widgets().await.as_string().unwrap_or_default();
                let entries = serde_json::from_str(&files).unwrap_or_default();
                let old_count = d.layout.extensions.len();
                let registry = register(&mut d, entries);
                let added = old_count != d.layout.extensions.len();
                data.set(d);
                b.catalog.set(registry);
                if added {
                    b.save();
                }
                u.board.set(Some(b));
                loaded.set(true)
            }
            Err(e) => notify(e),
        }
    });
    let open = move |i| {
        creating.set(!matches!(i, 0..=3));
        if !u.wide.get_untracked() {
            catalog.set(false);
        }
        text.set(String::new());
        index.set(None);
        opened.set(Some(i));
        daily.set(false);
        date.set(stamp(now() + 3600));
        if i == 11 || i == 6 {
            b.read(i, "")
        }
    };
    Effect::new(move |_| {
        if tab.get() != 1 && !u.wide.get_untracked() {
            catalog.set(false)
        }
        if loaded.get() {
            for i in [4, 6, 8, 11] {
                if pinned(i) || (tab.get() == 1 && i != 11 && !hidden(&data.get_untracked(), i)) {
                    b.read(i, "")
                }
            }
            if pinned(5)
                || pinned(7)
                || (tab.get() == 1 && data.with_untracked(|d| !hidden(d, 5) || !hidden(d, 7)))
            {
                b.read(5, "")
            }
        }
    });
    set_interval(
        move || {
            if loaded.get_untracked()
                && (opened.get_untracked() == Some(6)
                    || pinned(6)
                    || (tab.get_untracked() == 1 && data.with_untracked(|d| !hidden(d, 6))))
            {
                b.read(6, "")
            }
        },
        Duration::from_millis(1500),
    );
    set_interval(
        move || {
            let t = now();
            b.tick.set(t);
            if !loaded.get_untracked() {
                return;
            }
            let visible = |i| {
                pinned(i) || (tab.get_untracked() == 1 && data.with_untracked(|d| !hidden(d, i)))
            };
            if t % 1800 == 0 && visible(4) {
                b.read(4, "")
            }
            if t % 300 == 0 && (visible(5) || visible(7)) {
                b.read(5, "")
            }
            if t % 5 == 0 && visible(8) {
                b.read(8, "")
            }
            if data.with_untracked(|d| {
                d.timers.iter().any(|v| *v <= t)
                    || d.alarms
                        .iter()
                        .enumerate()
                        .any(|(j, v)| v.0 <= t && !d.off[j])
            }) {
                let mut messages = vec![];
                b.change(|d| {
                    d.timers.retain(|v| {
                        if *v <= t {
                            messages.push("Таймер завершён".to_owned());
                            false
                        } else {
                            true
                        }
                    });
                    for j in (0..d.alarms.len()).rev() {
                        if d.alarms[j].0 <= t && !d.off[j] {
                            messages.push(d.alarms[j].1.clone());
                            if d.daily[j] {
                                let at = &mut d.alarms[j].0;
                                *at += ((t - *at) / 86400 + 1) * 86400
                            } else {
                                remove(d, 3, j)
                            }
                        }
                    }
                });
                let message = messages.join(" · ");
                notify(message.clone());
                u.run(Input {
                    text: message,
                    ..op("notify")
                })
            }
        },
        Duration::from_secs(1),
    );
    let commit_layout = move |e: leptos::ev::Event| {
        if !edit.get_untracked() {
            return;
        }
        let Ok(tiles) = serde_json::from_str::<Vec<[i32; 4]>>(&event_target_value(&e)) else {
            return;
        };
        let mut next = data.get_untracked();
        if next.layout.tiles.len() != tiles.len() {
            return;
        }
        next.layout.tiles = tiles.clone();
        if tiles
            .iter()
            .enumerate()
            .all(|(i, &r)| hidden(&next, i) || valid(&next, i, r))
        {
            b.change(|d| d.layout.tiles = tiles)
        }
    };
    let indices = move || b.catalog.with(|m| m.keys().copied().collect::<Vec<_>>());
    let register_card = move |e: leptos::ev::Event| {
        let Ok((entries, key)) =
            serde_json::from_str::<(Vec<Extension>, String)>(&event_target_value(&e))
        else {
            return;
        };
        b.change(|d| {
            let registry = register(d, entries);
            if let Some((&idx, _)) = registry.iter().find(|(_, v)| v.0 == key) {
                if hidden(d, idx) {
                    toggle(d, idx)
                }
            }
            b.catalog.set(registry);
        });
        opened.set(None);
        if !u.wide.get_untracked() {
            catalog.set(false)
        }
        request_animation_frame(move || {
            if let Some(el) = grid.get_untracked() {
                if let Some(idx) = b
                    .catalog
                    .with_untracked(|m| m.iter().find(|(_, v)| v.0 == key).map(|v| *v.0))
                {
                    if let Ok(Some(tile)) = el.query_selector(&format!("[data-widget='{idx}']")) {
                        tile.scroll_into_view()
                    }
                }
            }
        });
    };
    view! {
    <div class="screen desktop" hidden=move||tab.get()!=1>
    <input type="hidden" id="register-widget" on:change=register_card/>
    <input type="hidden" id="commit-layout" on:change=commit_layout/>
    <div class="rail"><button id="open-catalog" title="Каталог" on:click=move |_|catalog.update(|v|*v=!*v)><i>""</i></button><button title="Редактор сетки" class:active=edit on:click=move |_|edit.update(|e|*e=!*e)><i>""</i></button><button title="Параметры" on:click=move |_|open(SETTINGS)><i>""</i></button></div>
    <aside class="catalog glass" class:expanded=catalog inert=move||(!catalog.get()).then_some("")><button on:click=move |_|catalog.set(false)><i>""</i><strong>"Рабочий стол"</strong></button>
    <button class="dock-edit" title="Изменить раскладку" class:active=edit on:click=move |_|edit.update(|e|*e=!*e)><i>{move||if edit.get(){""}else{""}}</i></button>
    <div class="pin-tabs"><button class:active=windows on:click=move |_|windows.set(true)>"Windows"</button><button class:active=move||!windows.get() on:click=move |_|windows.set(false)>"В AI Mate"</button></div>
    <div class="pin-list" hidden=move||!windows.get()>
    <small>"Закрепить на рабочем столе Windows"</small>
    <For each=indices key=|i|*i children=move|i|view!{
        <button data-pin=i disabled=move||!loaded.get() on:click=move |_|if !pinned(i){b.read(i,"")}><i>{move||b.icon(i)}</i>{move||b.title(i)}</button>
    }/>
    </div>
    <div class="pin-list" hidden=windows>
    <button on:click=move |_|{edit.update(|v|*v=!*v);if !u.wide.get_untracked(){catalog.set(false)}}><i>""</i>{move||if edit.get(){"Готово"}else{"Редактировать"}}</button>
    <button on:click=move |_|open(SETTINGS)><i>""</i>"Настройка виджетов"</button>
    <button disabled=move||!loaded.get() on:click=move |_|create_widget()><i>""</i>"Создать виджет"</button>
    <hr/><small>"Добавить виджеты"</small>
    <For each=indices key=|i|*i children=move|i|view!{<button hidden=move||!data.with(|d|hidden(d,i)) on:click=move |_|toggle_widget(i)><i>""</i>{move||b.title(i)}</button>}/>
    <small hidden=move||indices().into_iter().any(|i|data.with(|d|hidden(d,i)))>"Все виджеты на столе"</small><small>"На рабочем столе"</small>
    <For each=indices key=|i|*i children=move|i|view!{<button hidden=move||data.with(|d|hidden(d,i)) on:click=move |_|b.change(|d|toggle(d,i))><i>""</i>{move||b.title(i)}</button>}/>
    </div></aside>
    <button class="scrim" hidden=move||!catalog.get() on:click=move |_|catalog.set(false) aria-label="Закрыть панель"></button><div class="board"><div class="tiles" node_ref=grid class:arranging=edit data-layout=move||data.with(|d|serde_json::to_string(&d.layout.tiles).unwrap_or_default())>
    <For each=indices key=|i|*i children=move|i|view!{
    <button hidden data-open-widget=i on:click=move |_|{u.go(1);open(i)}></button>
    <div class="tile glass" data-widget=i class:editing=edit hidden=move||data.with(|d|hidden(d,i)) style=move||{let [x,y,w,h]=data.with(|d|d.layout.tiles[i]);format!("grid-column:{} / span {w};grid-row:{} / span {h}",x+1,y+1)}
    on:click=move |_|if !edit.get(){open(i)}>
    <strong hidden=move||matches!(i,8|9)&&!edit.get()><i>{move||b.icon(i)}</i><span>{move||if i==4{widgets::city(b)}else{b.title(i)}}</span>
    <small hidden=i!=0>{move||data.with(|d|d.notes.len())}</small>
    <small hidden=i!=2>{widgets::day_label}</small>
    <button hidden=move||edit.get()||!matches!(i,1|3) on:click=move |e|{e.stop_propagation();open(i);creating.set(true)}>"＋"</button>
    <button hidden=move||!edit.get() on:click=move |_|b.change(|d|toggle(d,i))>"×"</button><small hidden=edit>"›"</small></strong>
    {widgets::content(b,i)}
    <button class="pill" hidden=i!=0 on:click=move |e|{e.stop_propagation();open(0);creating.set(true)}> "+ Новая заметка"</button>
    <span class="resize" hidden=move||!edit.get()>"◢"</span>
    </div>
    }/></div></div>
    {move||opened.get().map(|i|{
    let add=move |_|{
    let s=text.get_untracked().trim().to_owned();let j=index.get_untracked();let when=date.get_untracked();
    if s.is_empty(){return}
    if i==3 && (when.len()!=16 || when.get(11..13).and_then(|h|h.parse::<u8>().ok()).is_none_or(|h|h>23)){notify("Укажите время от 00:00 до 23:59".into());return}
    let at=Date::parse(&when);
    if matches!(i,2|3)&&(!at.is_finite()||when.len()<10){notify("Укажите дату".into());return}
    b.change(|d|{match i{
    0=>if let Some(j)=j{d.notes[j]=s}else{d.notes.push(s)},
    1=>if let Some(j)=j{d.tasks[j].0=s}else{d.tasks.push((s,false));d.groups.push(b.list.get_untracked())},
    2=>{let item=(when[..10].to_owned(),s);if let Some(j)=j{d.events[j]=item}else{d.events.push(item)}},
    3=>{let item=((at/1000.)as i64,s);if let Some(j)=j{d.alarms[j]=item;d.daily[j]=daily.get_untracked()}else{d.alarms.push(item);d.off.push(false);d.daily.push(daily.get_untracked())}},
    _=>()
    }});
    text.set(String::new());index.set(None);creating.set(!matches!(i,0..=3));
    };
    view!{
    <div class="shade" on:click=move |_|opened.set(None)><div class="dialog glass" data-kind=i on:click=move |e|e.stop_propagation()>
    <div class="row modal-head"><h3><i>{move||b.icon(i)}</i>{move||b.title(i)}</h3><div hidden=i!=4 class="location">
    <details><summary>{move||widgets::city(b)}" ⌄"</summary><div class="place">
    <city-picker></city-picker>
    <input type="hidden" on:change=move|e|{
        if let Ok((id,name))=serde_json::from_str::<(i64,String)>(&event_target_value(&e)){
            b.forecast.set(Value::Null);
            b.change(|d|{d.city_id=id;d.city=name});b.read(4,"select")
        }
    }/>
    <button on:click=move |_|{b.forecast.set(Value::Null);b.change(|d|{d.city_id=0;d.city.clear()});b.read(4,"auto")}>"Геолокация Windows"</button>
    </div></details><button title="Обновить" on:click=move |_|b.read(4,"refresh")><i>""</i></button></div>
    <div><button hidden=move||!matches!(i,0..=3) on:click=move |_|{creating.set(true);index.set(None);text.set(String::new())}>"＋"</button><button title="Закрыть" on:click=move |_|opened.set(None)>"×"</button></div></div>
    {if i==4{widgets::forecast(b)}else if i==6{instruments::computer(b).into_any()}else if i==9{instruments::clock(b,true).into_any()}else if i==10{mail::panel().into_any()}else if matches!(i,5|7){
    widgets::market(b,i,true)
    }else if i==SETTINGS{view!{
    <button class="pill" disabled=move||!loaded.get() on:click=move |_|create_widget()>"＋ Создать виджет"</button>
    <div class="profiles"><For each=indices key=|j|*j children=move|j|view!{<button class:active=move||!data.with(|d|hidden(d,j)) on:click=move |_|toggle_widget(j)>{move||b.title(j)}</button>}/></div>
    {["Процессор","Память","Видеокарта","Температура и видеопамять"].into_iter().enumerate().map(|(j,label)|view!{
    <label class="row">{label}<input type="checkbox" prop:checked=move||!data.with(|d|d.sensors[j]) on:change=move |_|b.change(|d|d.sensors[j]=!d.sensors[j])/></label>
    }).collect_view()}
    <p>"Перетащите карточку на соседнюю, чтобы поменять их местами. Тяните за угол для изменения размера. Esc отменяет перемещение."</p><button class="pill" on:click=move |_|b.change(|d|{d.layout.tiles[..BUILTINS.len()].copy_from_slice(&Layout::default().tiles);
        d.layout.more.fill(true);d.layout.more[..BUILTINS.len()-7].fill(false);d.hidden=[false;7]})>"Сбросить сетку"</button>}.into_any()}
    else if i>=BUILTINS.len(){view!{<widget-view name=b.key(i) expanded="true"></widget-view>}.into_any()}
    else{view!{
    <div class="profiles list-picker" hidden=i!=1>{move||b.task_lists().into_iter().enumerate().map(|(j,n)|view!{
    <button class:active=move||b.list.get()==j on:click=move |_|{index.set(None);text.set(String::new());b.list.set(j)}>{n}</button>}).collect_view()}
    <button on:click=move |_|spawn_local(async move{if let Some(name)=mate_dialog("Название списка","","list").await.as_string(){b.change(|d|{d.lists.push(name);b.list.set(d.lists.len())})}})> "＋ Добавить список"</button></div>
    <div class="side-notes" hidden=i!=0><button class="pill" on:click=move |_|{index.set(None);text.set(String::new());creating.set(true)}>"＋ Новая заметка"</button>{move||data.get().notes.into_iter().enumerate().rev().map(|(j,n)|{let name=n.lines().next().unwrap_or_default().to_owned();view!{<button class:active=move||index.get()==Some(j) on:click=move |_|{index.set(Some(j));text.set(n.clone());creating.set(true)}>{name}</button>}}).collect_view()}</div>
    <div class="sheet">
    <div class="widget-focus" hidden=!matches!(i,4..=8|11)>{if matches!(i,4..=8|11){widgets::content(b,i)}else{().into_any()}}</div>
    {if i==8{view!{<div class="tracks">{move||data.with(|d|[("Избранное",&d.favorites),("Недавно играли",&d.recent_tracks)].into_iter().map(|(title,list)|view!{<h3>{title}</h3>{list.iter().map(|t|view!{<p>{t.replace('\n'," · ")}</p>}).collect_view()}<small hidden=!list.is_empty()>"Пока пусто"</small>}).collect_view())}</div>}.into_any()}else{().into_any()}}
    <div class="sheet-empty" hidden=move||creating.get()||!matches!(i,0..=3)||(i!=0&&!b.text(i).is_empty())>
    <span>{["Чистый лист. Добавь первую заметку — я запомню.","В этом списке пусто — можно выдохнуть.","Ничего не запланировано","Напоминаний пока нет — я наготове."].get(i).copied().unwrap_or_default()}</span></div>
    <button class="pill add-row" hidden=move||creating.get()||!matches!(i,0..=3) on:click=move |_|{creating.set(true);index.set(None);text.set(String::new())}>{["+ Новая заметка","+ Добавить задачу","+ Новое событие","+ Напоминание"].get(i).copied().unwrap_or_default()}</button>
    <div hidden=move||!matches!(i,0..=4)||!creating.get()>
    {if i==2{view!{<div class="week">{move||{
        let raw=date.get();let d=if raw.is_empty(){Date::new_0()}else if raw.len()==10{Date::new(&JsValue::from_str(&format!("{raw}T12:00")))}else{Date::new(&JsValue::from_str(&raw))};let first=first_day();
        let delta=(7+d.get_day()-first)%7;
        (0..7).map(|j|{
            let day=Date::new(&JsValue::from_f64(d.get_time()));
            day.set_date(1);
            let start=day.get_time()+((d.get_date() as i32-1-delta as i32+j as i32) as f64)*86400000.;
            let value=stamp((start/1000.)as i64);
            let num=Date::new(&JsValue::from_f64(start)).get_date();
            view!{<button class:active=j==delta on:click=move |_|date.set(value.clone())>{["Вс","Пн","Вт","Ср","Чт","Пт","Сб"][((j+first)%7)as usize]}<b>{num}</b></button>}
        }).collect_view()
    }}</div>}.into_any()}else{().into_any()}}
    <div class="schedule-fields" hidden=!matches!(i,2|3)>
    <input type="date" prop:value=move||{date.get().chars().take(10).collect::<String>()} on:input=move|e|{
        let day=event_target_value(&e);
        let old=date.get_untracked();
        date.set(if i==3{format!("{day}T{}",old.split_once('T').map(|v|v.1).unwrap_or("00:00"))}else{day})
    }/>
    <input hidden=i!=3 type="text" inputmode="numeric" placeholder="ЧЧ:ММ" aria-label="Время, 24 часа" maxlength="5"
        prop:value=move||date.get().split_once('T').map(|v|v.1.to_string()).unwrap_or_default()
        on:input=move |e|{
            let mut value=event_target_value(&e);
            if value.len()>=3 && value.bytes().all(|c|c.is_ascii_digit()){value.insert(2,':')}
            let old=date.get_untracked();
            date.set(format!("{}T{value}",old.split_once('T').map(|v|v.0).unwrap_or(&old)))
        }/>
    </div>
    <label hidden=i!=3><input type="checkbox" prop:checked=daily on:change=move|e|daily.set(event_target_checked(&e))/>" Ежедневно"</label>
    <textarea rows=if i==0{"6"}else{"1"} placeholder="Введите текст" prop:value=text on:input=move|e|text.set(event_target_value(&e))></textarea>
    <button hidden=move||i!=0||index.get().is_none() on:click=move |_|{if let Some(j)=index.get_untracked(){b.change(|d|remove(d,0,j));index.set(None);text.set(String::new());creating.set(false)}}>"Удалить"</button>
    <button class="primary" on:click=add>{move||if index.get().is_some(){"Сохранить"}else{"+ Добавить"}}</button></div>
    {move||{let d=data.get();let rows:Vec<(usize,String)>=match i{
    0=>vec![],
    1=>d.tasks.iter().enumerate().filter(|(j,_)|d.groups[*j]==b.list.get()).map(|(j,t)|(j,t.0.clone())).collect(),
    2=>d.events.iter().map(|t|format!("{}  {}",t.0,t.1)).enumerate().collect(),
    3=>d.alarms.iter().map(|t|format!("{}  {}",stamp(t.0),t.1)).enumerate().collect(),
    _=>vec![]};
    rows.into_iter().rev().map(|(j,label)|view!{
    <div class="row record" class:done=i==1&&d.tasks[j].1><button hidden=!matches!(i,1|3) on:click=move |_|b.change(|d|if i==1{d.tasks[j].1=!d.tasks[j].1}else{d.off[j]=!d.off[j]})>{if i==1&&d.tasks[j].1||i==3&&!d.off[j]{"☑"}else{"☐"}}</button>
    <button on:click=move |_|{let d=data.get_untracked();index.set(Some(j));creating.set(true);text.set(match i{0=>d.notes[j].clone(),1=>d.tasks[j].0.clone(),2=>{date.set(d.events[j].0.clone());d.events[j].1.clone()},3=>{date.set(stamp(d.alarms[j].0));daily.set(d.daily[j]);d.alarms[j].1.clone()},_=>String::new()})}>{label}</button>
    <button on:click=move |_|{b.change(|d|remove(d,i,j));index.set(None);text.set(String::new())}>"×"</button></div>
    }).collect_view()}}
    <div class="profiles">
    <button hidden=!matches!(i,4..=8|11) on:click=move |_|b.read(i,"")>"Обновить"</button>
    {[(11,"storage","Хранилище"),(11,"cleanup","Рекомендации по очистке")].into_iter().map(|(j,cmd,label)|view!{<button class="pill" hidden=i!=j on:click=move |_|if i==8{b.read(i,cmd)}else{u.run(op(cmd))}>{label}</button>}).collect_view()}</div>
    </div>}.into_any()}}
    </div></div>
    }
    })}
    </div>
    }
}
