use super::*;
#[path = "widgets.rs"]
mod widgets;
use js_sys::Date;
use serde_json::Value;
const NAMES: [&str; 12] = [
    "Заметки",
    "Мои задачи",
    "Сегодня",
    "Напоминания",
    "Погода",
    "USD / EUR",
    "Компьютер",
    "BTC / USD",
    "Музыка",
    "Часы",
    "Почта",
    "Оптимизация",
];
const GLYPHS: [&str; 12] = ["", "", "", "", "", "", "", "", "", "", "", ""];
fn hidden(d: &Data, i: usize) -> bool {
    if i < 7 {
        d.hidden[i]
    } else {
        d.layout.more[i - 7]
    }
}
fn toggle(d: &mut Data, i: usize) {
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
struct Board {
    data: Sig<Data>,
    feed: Sig<[String; 12]>,
    cover: Sig<String>,
    sampling: Sig<bool>,
    stats: Sig<Value>,
    playing: Sig<bool>,
    forecast: Sig<Value>,
    rates: Sig<Value>,
    tick: Sig<i64>,
    list: Sig<usize>,
}
impl Board {
    fn change(self, f: impl FnOnce(&mut Data)) {
        self.data.update(f);
        let board = Some(self.data.get_untracked());
        spawn_local(async move {
            if let Err(e) = work::<bool>(Input {
                board,
                ..op("desk")
            })
            .await
            {
                notify(e)
            }
        })
    }
    fn read(self, i: usize, cmd: &str) {
        if i==6 {if self.sampling.get_untracked(){return}self.sampling.set(true)}
        let manual = !cmd.is_empty();
        let mut a = op(match i {
            4 => "weather",
            5 | 7 => "rates",
            6 => "system",
            8 => "media",
            11 => "temp",
            _ => return,
        });
        a.text = if i == 4 {
            self.data.get_untracked().city
        } else {
            cmd.into()
        };
        if i==4 && !manual {
            if let Ok((city,t,v))=serde_json::from_str::<(String,i64,Value)>(&local("weatherCache")){
                if city==a.text && (0..3600).contains(&(now()-t)){
                    self.forecast.set(v);
                    if now()-t<600{return}
                }
            }
        }
        spawn_local(async move {
            let city=a.text.clone();
            let result=work::<Value>(a).await;
            if i==6 {self.sampling.set(false)}
            if i==4 && city!=self.data.get_untracked().city{return}
            match result {
                Ok(v) if i==4 => {
                    if let Ok(cache)=serde_json::to_string(&(city,now(),&v)){remember("weatherCache",&cache)}
                    self.forecast.set(v)
                },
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
                                let rate = |x: &str| v[x].as_str()?.parse::<f64>().ok();
                                let value = rate(&pair[1])? / rate(&pair[0])?;
                                value.is_finite().then_some((key, value))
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
                Ok(v) if i==6=>self.stats.set(v),
                Ok(v) if i == 8 => {
                    self.playing.set(v["playing"].as_bool().unwrap_or_default());
                    if let Some(track)=v["name"].as_str().filter(|s|!s.trim().is_empty()){
                        if self.data.with_untracked(|d|d.recent_tracks.first().map(String::as_str)!=Some(track)){
                            self.change(|d|{d.recent_tracks.retain(|t|t!=track);d.recent_tracks.insert(0,track.to_owned());d.recent_tracks.truncate(20)})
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
                    if i==8{self.cover.set(String::new());self.playing.set(false)}
                    if i==4 {self.forecast.set(Value::String(e.clone()))}
                    if manual || (self.feed.with_untracked(|f| f[i] != e) && e != "Нет активного плеера") {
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
            5 | 7 => {
                let [a, b] = &d.layout.pairs[usize::from(i == 7)];
                self.rates.with(|v| {
                    let rate = |s: &String| v[s.as_str()].as_str()?.parse::<f64>().ok();
                    match (rate(a), rate(b)) {
                        (Some(x), Some(y)) => format!("{:.3}", y / x),
                        _ => "Обновить".into(),
                    }
                })
            }
            9 => { self.tick.get();clock_text() },
            10 => "Gmail  ·  Outlook".into(),
            _ => self.feed.with(|f| f[i].clone()),
        }
    }
}
#[component]
pub fn Desktop() -> impl IntoView {
    let u = ui();
    let tab = u.tab;
    let b = Board {
        data: sig(),
        feed: sig(),
        cover: sig(),
        sampling:sig(),stats:sig(),playing:sig(),forecast: sig(),
        rates: sig(),
        tick: RwSignal::new(now()),
        list: sig(),
    };
    let data = b.data;
    let loaded = sig::<bool>();
    let edit = sig::<bool>();
    let catalog = sig::<bool>();
    let creating = sig::<bool>();
    let opened = sig::<Option<usize>>();
    let text = sig::<String>();
    let date = RwSignal::new(stamp(now() + 3600));
    let daily = sig::<bool>();
    let index = sig::<Option<usize>>();
    let graph = sig::<Vec<f64>>();
    let period = sig::<i64>();
    let drag = sig::<Option<(usize, bool, i32, i32)>>();
    let grid = NodeRef::<leptos::html::Div>::new();
    spawn_local(async move {
        match work::<Data>(op("desk")).await {
            Ok(mut d) => {
                d.groups.resize(d.tasks.len(), 0);
                d.daily.resize(d.alarms.len(), false);
                d.off.resize(d.alarms.len(), false);
                data.set(d);
                loaded.set(true)
            }
            Err(e) => notify(e),
        }
    });
    let open = move |i| {
        creating.set(!matches!(i, 0..=3));
        catalog.set(false);
        period.set(0);
        graph.set(vec![]);
        text.set(if i == 4 {
            data.get_untracked().city
        } else {
            String::new()
        });
        index.set(None);
        opened.set(Some(i));
        daily.set(false);
        date.set(stamp(now() + 3600));
        if i == 11 {
            b.read(i, "")
        }
    };
    Effect::new(move |_| {
        if tab.get()!=1 {catalog.set(false)}
        if tab.get() == 1 && loaded.get() {
            for i in [4, 5, 6, 8] {
                if !hidden(&data.get_untracked(), i) {
                    b.read(i, "")
                }
            }
        }
    });
    set_interval(move||{
        if tab.get_untracked()==1 && loaded.get_untracked() && data.with_untracked(|d|!hidden(d,6)){b.read(6,"")}
    },Duration::from_millis(1500));
    set_interval(
        move || {
            let t = now();
            b.tick.set(t);
            if !loaded.get_untracked() {
                return;
            }
            if tab.get_untracked()==1 && t%1800==0 && !hidden(&data.get_untracked(),4){b.read(4,"")}
            if tab.get_untracked() == 1 && t % 5 == 0 {
                for i in [8] {
                    if !hidden(&data.get_untracked(), i) {
                        b.read(i, "")
                    }
                }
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
    let drop_tile = move |e: leptos::ev::MouseEvent| {
        if let Some((i, size, x, y)) = drag.get_untracked() {
            drag.set(None);
            let unit = (grid.get_untracked().unwrap().client_width() + 12) as f64 / 12.;
            let dx = ((e.client_x() - x) as f64 / unit).round() as i32;
            let dy = ((e.client_y() - y) as f64 / unit).round() as i32;
            let d = data.get_untracked();
            let mut r = d.layout.tiles[i];
            let k = if size { 2 } else { 0 };
            r[k] += dx;
            r[k + 1] += dy;
            if valid(&d, i, r) {
                b.change(|d| d.layout.tiles[i] = r)
            } else {
                notify("Карточка выходит за сетку или пересекает соседнюю".into())
            }
        }
    };
    view! {
    <div class="screen" hidden=move||tab.get()!=1 on:mouseup=drop_tile on:mouseleave=move |_|drag.set(None)>
    <div class="rail"><button id="open-catalog" title="Каталог" on:click=move |_|catalog.update(|v|*v=!*v)><i>""</i></button><button title="Редактор сетки" class:active=edit on:click=move |_|edit.update(|e|*e=!*e)><i>""</i></button><button title="Параметры" on:click=move |_|open(13)><i>""</i></button></div>
    <aside class="catalog glass" class:expanded=catalog inert=move||(!catalog.get()).then_some("")><button on:click=move |_|catalog.set(false)><i>""</i><strong>"Рабочий стол"</strong></button>
    <button on:click=move |_|{edit.update(|v|*v=!*v);catalog.set(false)}><i>""</i>"Редактировать"</button>
    <button on:click=move |_|open(13)><i>""</i>"Настройка виджетов"</button><hr/><small>"Добавить виджеты"</small>
    {NAMES.into_iter().enumerate().map(|(i,name)|view!{<button hidden=move||!data.with(|d|hidden(d,i)) on:click=move |_|{b.change(|d|toggle(d,i));b.read(i,"")}><i>""</i>{name}</button>}).collect_view()}
    <small hidden=move||data.with(|d|(0..12).any(|i|hidden(d,i)))>"Все виджеты на столе"</small><small>"На рабочем столе"</small>
    {NAMES.into_iter().enumerate().map(|(i,name)|view!{<button hidden=move||data.with(|d|hidden(d,i)) on:click=move |_|b.change(|d|toggle(d,i))><i>""</i>{name}</button>}).collect_view()}
    </aside>
    <button class="scrim" hidden=move||!catalog.get() on:click=move |_|catalog.set(false) aria-label="Закрыть панель"></button><div class="board"><div class="tiles" node_ref=grid>
    {(0..12usize).map(|i|view!{
    <div class="tile glass" data-widget=i class:editing=edit hidden=move||data.with(|d|hidden(d,i)) style=move||{let [x,y,w,h]=data.with(|d|d.layout.tiles[i]);format!("grid-column:{} / span {w};grid-row:{} / span {h}",x+1,y+1)}
    on:mousedown=move|e|{if edit.get(){drag.set(Some((i,false,e.client_x(),e.client_y())))}}
    on:click=move |_|if !edit.get(){open(i)}>
    <strong hidden=move||matches!(i,8|9)&&!edit.get()><i>{GLYPHS[i]}</i><span>{move||if matches!(i,5|7){data.with(|d|d.layout.pairs[usize::from(i==7)].join(" / "))}else if i==4{widgets::city(b)}else{NAMES[i].into()}}</span>
    <small hidden=i!=0>{move||data.with(|d|d.notes.len())}</small>
    <small hidden=i!=2>{widgets::day_label}</small>
    <button hidden=move||edit.get()||!matches!(i,1|3) on:click=move |e|{e.stop_propagation();open(i);creating.set(true)}>"＋"</button>
    <button hidden=move||!edit.get() on:click=move |_|b.change(|d|toggle(d,i))>"×"</button><small hidden=edit>"›"</small></strong>
    {widgets::content(b,i)}
    <button class="pill" hidden=i!=0 on:click=move |e|{e.stop_propagation();open(0);creating.set(true)}> "+ Новая заметка"</button>
    <span class="resize" hidden=move||!edit.get() on:mousedown=move |e|{e.stop_propagation();drag.set(Some((i,true,e.client_x(),e.client_y())))}>"◢"</span>
    </div>
    }).collect_view()}</div></div>
    {move||opened.get().map(|i|{
    let add=move |_|{
    let s=text.get_untracked().trim().to_owned();let j=index.get_untracked();let when=date.get_untracked();
    if s.is_empty()&&i!=4{return}
    let at=Date::parse(&when);
    if matches!(i,2|3)&&(!at.is_finite()||when.len()<10){notify("Укажите дату".into());return}
    if i==9&&!matches!(s.parse::<i64>(),Ok(1..=525600)){notify("Задайте время в минутах".into());return}
    b.change(|d|{match i{
    0=>if let Some(j)=j{d.notes[j]=s}else{d.notes.push(s)},
    1=>if let Some(j)=j{d.tasks[j].0=s}else{d.tasks.push((s,false));d.groups.push(b.list.get_untracked())},
    2=>{let item=(when[..10].to_owned(),s);if let Some(j)=j{d.events[j]=item}else{d.events.push(item)}},
    3=>{let item=((at/1000.)as i64,s);if let Some(j)=j{d.alarms[j]=item;d.daily[j]=daily.get_untracked()}else{d.alarms.push(item);d.off.push(false);d.daily.push(daily.get_untracked())}},
    4=>d.city=s,9=>d.timers.push(now()+60*s.parse::<i64>().unwrap()),_=>()
    }});
    if i==4{b.read(4,"")}else{text.set(String::new())}index.set(None);creating.set(!matches!(i,0..=3));
    };
    view!{
    <div class="shade" on:click=move |_|opened.set(None)><div class="dialog glass" data-kind=i on:click=move |e|e.stop_propagation()>
    <div class="row modal-head"><h3><i>{GLYPHS.get(i).copied().unwrap_or("")}</i>{NAMES.get(i).copied().unwrap_or("Настройка виджетов")}</h3><div hidden=i!=4 class="location">
    <details><summary>{move||widgets::city(b)}" ⌄"</summary><div class="place">
    <input placeholder="Город" prop:value=text on:input=move|e|text.set(event_target_value(&e))/>
    <button on:click=add>"Сохранить"</button>
    <button on:click=move |_|{text.set(String::new());b.change(|d|d.city.clear());b.read(4,"auto")}>"Геолокация Windows"</button>
    </div></details><button title="Обновить" on:click=move |_|b.read(4,"refresh")><i>""</i></button></div>
    <div><button hidden=move||!matches!(i,0..=3) on:click=move |_|{creating.set(true);index.set(None);text.set(String::new())}>"＋"</button><button title="Закрыть" on:click=move |_|opened.set(None)>"×"</button></div></div>
    {if i==4{widgets::forecast(b)}else if i==12{view!{<div class="profiles">{NAMES.into_iter().enumerate().map(|(j,n)|view!{<button class:active=move||!data.with(|d|hidden(d,j)) on:click=move |_|b.change(|d|toggle(d,j))>{n}</button>}).collect_view()}</div>}.into_any()}
    else if i==13{view!{
    {["Процессор","Память","Видеокарта","Температура и видеопамять"].into_iter().enumerate().map(|(j,label)|view!{
    <label class="row">{label}<input type="checkbox" prop:checked=move||!data.with(|d|d.sensors[j]) on:change=move |_|b.change(|d|d.sensors[j]=!d.sensors[j])/></label>
    }).collect_view()}
    <p>"В редакторе перемещайте карточки мышью. Тяните за угол для изменения размера."</p><button class="pill" on:click=move |_|b.change(|d|{d.layout=Layout::default();d.hidden=[false;7]})>"Сбросить сетку"</button>}.into_any()}
    else{view!{
    <div class="profiles list-picker" hidden=i!=1>{move||std::iter::once("Мои задачи".into()).chain(data.get().lists).enumerate().map(|(j,n)|view!{
    <button class:active=move||b.list.get()==j on:click=move |_|{index.set(None);text.set(String::new());b.list.set(j)}>{n}</button>}).collect_view()}
    <button on:click=move |_|if let Ok(Some(name))=web_sys::window().unwrap().prompt_with_message("Название списка"){if !name.trim().is_empty(){b.change(|d|{d.lists.push(name);b.list.set(d.lists.len())})}}> "＋ Добавить список"</button></div>
    <div class="side-notes" hidden=i!=0><button class="pill" on:click=move |_|{index.set(None);text.set(String::new());creating.set(true)}>"＋ Новая заметка"</button>{move||data.get().notes.into_iter().enumerate().rev().map(|(j,n)|{let name=n.lines().next().unwrap_or_default().to_owned();view!{<button class:active=move||index.get()==Some(j) on:click=move |_|{index.set(Some(j));text.set(n.clone());creating.set(true)}>{name}</button>}}).collect_view()}</div>
    <div class="sheet">
    <div class="widget-focus" hidden=!matches!(i,4..=8|11)>{if matches!(i,4..=8|11){widgets::content(b,i)}else{().into_any()}}</div>
    {if i==8{view!{<div class="tracks">{move||data.with(|d|[("Избранное",&d.favorites),("Недавно играли",&d.recent_tracks)].into_iter().map(|(title,list)|view!{<h3>{title}</h3>{list.iter().map(|t|view!{<p>{t.replace('\n'," · ")}</p>}).collect_view()}<small hidden=!list.is_empty()>"Пока пусто"</small>}).collect_view())}</div>}.into_any()}else{().into_any()}}
    <div class="sheet-empty" hidden=move||creating.get()||!matches!(i,0..=3)||(i!=0&&!b.text(i).is_empty())>
    <span>{["Чистый лист. Добавь первую заметку — я запомню.","В этом списке пусто — можно выдохнуть.","Ничего не запланировано","Напоминаний пока нет — я наготове."].get(i).copied().unwrap_or_default()}</span></div>
    <button class="pill add-row" hidden=move||creating.get()||!matches!(i,0..=3) on:click=move |_|{creating.set(true);index.set(None);text.set(String::new())}>{["+ Новая заметка","+ Добавить задачу","+ Новое событие","+ Напоминание"].get(i).copied().unwrap_or_default()}</button>
    <div hidden=move||!matches!(i,0..=4|9)||!creating.get()>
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
    <input hidden=!matches!(i,2|3) type=if i==2{"date"}else{"datetime-local"} prop:value=move||if i==2{date.get().chars().take(10).collect::<String>()}else{date.get()} on:input=move|e|date.set(event_target_value(&e))/>
    <label hidden=i!=3><input type="checkbox" prop:checked=daily on:change=move|e|daily.set(event_target_checked(&e))/>" Ежедневно"</label>
    <textarea rows=if i==0{"6"}else{"1"} placeholder=if i==9{"Минуты"}else if i==4{"Город или геолокация Windows"}else{"Введите текст"} prop:value=text on:input=move|e|text.set(event_target_value(&e))></textarea>
    <button hidden=move||i!=0||index.get().is_none() on:click=move |_|{if let Some(j)=index.get_untracked(){b.change(|d|remove(d,0,j));index.set(None);text.set(String::new());creating.set(false)}}>"Удалить"</button>
    <button class="primary" on:click=add>{move||if i==9{"Запустить"}else if index.get().is_some()||i==4{"Сохранить"}else{"+ Добавить"}}</button></div>
    {move||{let d=data.get();let rows:Vec<(usize,String)>=match i{
    0=>vec![],
    1=>d.tasks.iter().enumerate().filter(|(j,_)|d.groups[*j]==b.list.get()).map(|(j,t)|(j,t.0.clone())).collect(),
    2=>d.events.iter().map(|t|format!("{}  {}",t.0,t.1)).enumerate().collect(),
    3=>d.alarms.iter().map(|t|format!("{}  {}",stamp(t.0),t.1)).enumerate().collect(),
    9=>d.timers.iter().map(|t|format!("{} с",t-b.tick.get())).enumerate().collect(),_=>vec![]};
    rows.into_iter().rev().map(|(j,label)|view!{
    <div class="row record" class:done=i==1&&d.tasks[j].1><button hidden=!matches!(i,1|3) on:click=move |_|b.change(|d|if i==1{d.tasks[j].1=!d.tasks[j].1}else{d.off[j]=!d.off[j]})>{if i==1&&d.tasks[j].1||i==3&&!d.off[j]{"☑"}else{"☐"}}</button>
    <button on:click=move |_|{let d=data.get_untracked();index.set(Some(j));creating.set(true);text.set(match i{0=>d.notes[j].clone(),1=>d.tasks[j].0.clone(),2=>{date.set(d.events[j].0.clone());d.events[j].1.clone()},3=>{date.set(stamp(d.alarms[j].0));daily.set(d.daily[j]);d.alarms[j].1.clone()},_=>String::new()})}>{label}</button>
    <button on:click=move |_|{b.change(|d|remove(d,i,j));index.set(None);text.set(String::new())}>"×"</button></div>
    }).collect_view()}}
    <div hidden=!matches!(i,5|7)>
    {[7,30,90].into_iter().map(|days|view!{<button class:active=move||period.get()==days on:click=move |_|{
    period.set(days);graph.set(vec![]);
    let pair=data.get_untracked().layout.pairs[usize::from(i==7)].clone();
    spawn_local(async move{
    let mut points=work::<Vec<f64>>(Input{text:pair[0].clone(),arg:pair[1].clone(),id:days,..op("chart")}).await.unwrap_or_default();
    if points.len()<2{points=data.with_untracked(|d|d.quotes.get(&pair.join("-")).into_iter().flatten().filter(|p|p.0>now()-days*86400).map(|p|p.1).collect())}
    if period.get_untracked()==days{graph.set(points)}
    })
    }>{days}" д"</button>}).collect_view()}
    {move||{let g=graph.get();if g.len()<2{return view!{<small>"Недостаточно данных"</small>}.into_any()}
    let lo=g.iter().copied().fold(f64::INFINITY,f64::min);let hi=g.iter().copied().fold(f64::NEG_INFINITY,f64::max);
    let points=g.iter().enumerate().map(|(x,y)|format!("{},{}",500*x/(g.len()-1),110.-100.*(y-lo)/(hi-lo).max(0.0000001))).collect::<Vec<_>>().join(" ");
    view!{<svg viewBox="0 0 500 120"><polyline points=points fill="none" stroke="#8ce5b8" stroke-width="2"/></svg><small>{format!("Мин. {lo:.4} · Макс. {hi:.4}")}</small>}.into_any()
    }} </div>
    <div class="profiles">
    <button hidden=!matches!(i,4..=8|11) on:click=move |_|b.read(i,"")>"Обновить"</button>
    <button hidden=!matches!(i,5|7) on:click=move |_|{if let Ok(Some(pair))=web_sys::window().unwrap().prompt_with_message("Валютная пара, например EUR/USD"){if let Some((a,z))=pair.split_once('/'){b.change(|d|d.layout.pairs[usize::from(i==7)]=[a.trim().to_uppercase(),z.trim().to_uppercase()]);b.read(i,"")}}}>"Выбрать пару"</button>
    {[(10,"gmail","Gmail"),(10,"outlook","Outlook"),(11,"storage","Хранилище"),(11,"cleanup","Рекомендации по очистке")].into_iter().map(|(j,cmd,label)|view!{<button class="pill" hidden=i!=j on:click=move |_|if i==8{b.read(i,cmd)}else{u.run(op(cmd))}>{label}</button>}).collect_view()}</div>
    </div>}.into_any()}}
    </div></div>
    }
    })}
    </div>
    }
}
