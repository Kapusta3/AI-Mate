use super::*;
pub(super) fn market(b: Board, i: usize, expanded: bool) -> AnyView {
    let slot = usize::from(i == 7);
    let snapshot = move || {
        b.data.with(|d| {
            b.rates.with(|v| {
                let pair = &d.layout.pairs[slot];
                let codes = if expanded {
                    v.as_object().map(|m| m.keys().collect::<Vec<_>>())
                } else {
                    None
                };
                serde_json::json!({"pair":pair.join("-"),"price":rate(v,pair),
                    "quotes":d.quotes.get(&pair.join("-")),"codes":codes})
                .to_string()
            })
        })
    };
    if !expanded {
        return view! {<mate-quote snapshot=snapshot></mate-quote>}.into_any();
    }
    view!{
        <mate-market snapshot=snapshot></mate-market>
        <input type="hidden" class="pair-change" on:change=move|e|{
            let value=event_target_value(&e);
            if value=="refresh"{b.read(i,"refresh");return}
            let Some((x,y))=value.split_once('-') else{return};
            if x!=y && [x,y].iter().all(|s|(1..=12).contains(&s.len())&&s.bytes().all(|c|c.is_ascii_alphanumeric())){
                b.change(|d|d.layout.pairs[slot]=[x.into(),y.into()]);
                preload_chart(&value,false);
                if b.rates.with_untracked(Value::is_null){b.read(i,"")}
            }
        }/>
    }.into_any()
}

fn sky(code: &Value, day: &Value) -> impl IntoView {
    let kind = match code.as_i64() {
        Some(0) if day == 0 => "night",
        Some(0) => "sun",
        Some(1..=3) => "clouds",
        Some(45..=48) => "fog",
        Some(71..=77 | 85..=86) => "snow",
        Some(95..) => "storm",
        Some(_) => "rain",
        None => "none",
    };
    view! {<aside class="weather-sky" data-sky=kind aria-hidden="true">
        {(0..2).map(|_|view!{<svg viewBox="0 0 100 70"><path d="M25 62a18 18 0 0 1-3-36A27 27 0 0 1 74 22a20 20 0 0 1 0 40Z"/></svg>}).collect_view()}
        {(0..if matches!(kind,"rain"|"snow"|"storm"|"night"){32}else{0}).map(|j|{
            let style=format!("left:{}%;--delay:-{}ms;--speed:{};--alpha:{};",(j*41+5)%103,j*337,0.7+(j*17%11) as f32*0.07,0.15+(j*5%9) as f32*0.05);
            view!{<u style=style></u>}
        }).collect_view()}
    </aside>}
}

fn today() -> String {
    let d = Date::new_0();
    format!(
        "{} {}",
        d.get_date(),
        [
            "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек"
        ][d.get_month() as usize]
    )
}
fn reading(b: Board, key: &str, unit: &str) -> String {
    b.stats.with(|v| {
        v[key]
            .as_u64()
            .map(|n| format!("{n}{unit}"))
            .unwrap_or("—".into())
    })
}
fn available(b: Board) -> bool {
    b.feed.with(|f| f[8].contains('\n'))
}
fn tile(b: Board, i: usize) -> AnyView {
    let data = b.data;
    match i{
 0=>view!{<div class="paper">{move||b.text(0)}</div>}.into_any(),
 1|2=>view!{
 <div class="agenda">{move||{
 let s=b.text(i);
 if s.is_empty(){view!{<div class="empty">{if i==1{view!{<svg class="tasks-icon" viewBox="0 0 48 48" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="7" width="30" height="36" rx="8"/><rect x="17" y="4" width="14" height="7" rx="3" fill="#454752"/><path d="m16 25 5 5 11-12"/></svg>}.into_any()}else{view!{<i>{BUILTINS[i].1}</i>}.into_any()}}{if i==1{"В этом списке пусто — можно выдохнуть."}else{"Ничего не запланировано"}}</div>}.into_any()}
 else if i==1{data.with(|d|d.tasks.iter().enumerate().filter(|(j,_)|d.groups[*j]==b.list.get()).map(|(j,(t,done))|{
 let text=t.clone();view!{<button class:checked=*done on:click=move|e|{e.stop_propagation();b.change(|d|d.tasks[j].1=!d.tasks[j].1)}>{if *done{"☑ "}else{"☐ "}}{text}</button>}
 }).collect_view()).into_any()}else{view!{<p>{s}</p>}.into_any()}
 }}</div>
 <em hidden=move||i==1||!b.text(i).is_empty()>"Сегодня без событий. Отдых — тоже план."</em>
 }.into_any(),
 3=>view!{<div class="alarm-preview">{move||{let s=b.text(3);if s.is_empty(){"Напоминаний пока нет — я наготове.".into()}else{s}}}</div>}.into_any(),
 4=>view!{<div class="weather">{move||{
 b.forecast.with(|v|{
 let c=&v["current"];let (glyph,label)=condition(&c["weather_code"],&c["is_day"]);
 let caption=match label{
 "Пасмурно"=>"Сегодня пасмурно. Я пригляжу за небом.",
 "Ясно"=>"Небо ясное. Можно прогуляться.",
 "Дождь"|"Сильный дождь"=>"Сегодня дождь. Захвати зонт.",
 "Снег"|"Сильный снег"=>"За окном снег. Одевайся теплее.",
 "Гроза"=>"Гремит гроза. Лучше остаться дома.",
 "Переменная облачность"=>"Облака то и дело закрывают небо.",
 "Туман"=>"На улице туман. Береги себя.",
 _ if v.is_null()=>"Определяю погоду…",_=>"Выберите город"
 };
 view!{{sky(&c["weather_code"],&c["is_day"])}<div><i>{if c["weather_code"]==3 && c["is_day"]==0{condition(&Value::from(2),&c["is_day"]).0}else{glyph}}</i>{deg(&c["temperature_2m"])}</div><em>{caption}</em>}
 })
 }}</div>}.into_any(),
 5|7=>market(b,i,false),
 _ if i>=BUILTINS.len()=>view!{<widget-view name=b.key(i)></widget-view>}.into_any(),
 6=>view!{<div class="computer">
 <div hidden=move||data.with(|d|d.sensors[0])>{move||reading(b,"cpu","%")}<small>" ЦП"</small></div>
 <em>{move||b.stats.with(|s|match s["cpu"].as_u64(){Some(80..)=>"Компьютер занят — запущено что-то тяжёлое.",Some(60..)=>"Есть нагрузка, но пока справляемся.",Some(_)=>"Работаем в спокойном темпе.",None=>"Собираю показатели…"})}</em>
 <div class="meters">{[("ОЗУ","ram","%"),("ГП","gpu","%"),("ТЕМП","temp","°C")].into_iter().enumerate().map(|(j,(name,key,unit))|view!{
 <div hidden=move||data.with(|d|d.sensors[j+1])><b>{name}</b><span hidden=j==2><b style:width=move||b.stats.with(|v|format!("{}%",v[key].as_u64().unwrap_or_default().min(100)))></b></span><b>{move||reading(b,key,unit)}</b></div>
 }).collect_view()}</div>
 <small class="details">{move||b.stats.with(|s|{
 let mut info=vec![];
 let off=data.with(|d|d.sensors);
 if !off[1]{if let (Some(a),Some(z))=(s["used"].as_f64(),s["total"].as_f64()){info.push(format!("Память  {a:.1} / {z:.1} ГБ"))}}
 if !off[3]{if let Some(v)=s["vram"].as_u64(){info.push(format!("VRAM  {v} МБ"))}if let Some(n)=s["fan"].as_u64(){info.push(format!("Кулер  {n}%"))}}
 info.join(" · ")
 })}</small></div>}.into_any(),
 10=>mail::tile().into_any(),
 8=>view!{<div class="player">
 <div class="art"><i>"♪"</i><img hidden=move||b.cover.with(String::is_empty) src=b.cover alt=""/></div>
 <div class="track-info"><div class="song"><strong>{move||if available(b){b.text(8).lines().next().unwrap_or_default().to_owned()}else{"Ничего не играет".into()}}</strong>
 <button title="Избранное" disabled=move||!available(b) on:click=move|e|{e.stop_propagation();let t=b.text(8);b.change(|d|if d.favorites.contains(&t){d.favorites.retain(|v|*v!=t)}else{d.favorites.push(t)})}>
 {move||if data.with(|d|d.favorites.contains(&b.text(8))){"♥"}else{"♡"}}</button>
 <button title="Недавно играли" class="queue"><svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-linecap="round" stroke-width="1.5"><path d="M1 4h13M1 9h8M1 14h6m7 1V6l4 2"/><circle cx="12" cy="15" r="2"/></svg></button></div>
 <small>{move||b.text(8).lines().nth(1).unwrap_or_default().to_owned()}</small>
 <div class="transport">{[("prev","","Предыдущий"),("play","","Воспроизведение или пауза"),("next","","Следующий")].into_iter().map(|(cmd,g,title)|view!{
 <button title=title disabled=move||!available(b) on:click=move|e|{e.stop_propagation();b.read(8,cmd)}><i>{move||if cmd=="play"&&b.playing.get(){""}else{g}}</i></button>}).collect_view()}</div></div></div>}.into_any(),
 9=>instruments::clock(b,false).into_any(),
 _=>view!{<div>{move||{let s=b.text(i);if s.is_empty(){"Проверить хранилище".into()}else{s}}}</div>}.into_any()
 }
}
pub(super) fn day_label() -> String {
    today()
}
pub(super) fn content(b: Board, i: usize) -> AnyView {
    tile(b, i)
}

pub(super) fn city(b: Board) -> String {
    b.forecast
        .with(|v| v["city"].as_str().map(str::to_owned))
        .unwrap_or_else(|| {
            let name = b.data.with(|d| d.city.clone());
            if name.is_empty() || b.data.with(|d| d.city_id == 0) {
                "Выбрать город".into()
            } else {
                name
            }
        })
}
fn condition(code: &Value, day: &Value) -> (impl IntoView, &'static str) {
    let cloud = "M6 17a4 4 0 0 1-.7-7.9A6.2 6.2 0 0 1 17.4 8a4.5 4.5 0 0 1 .1 9";
    let (path,label)=match code.as_i64(){
        Some(0) if day==0=>("M20 14A9 9 0 0 1 10 3a9 9 0 1 0 10 11","Ясно"),
        Some(0)=>("M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0 M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1","Ясно"),
        Some(1..=2) if day==0=>("M4 13A9 9 0 0 1 13 2a7 7 0 0 0 8 9q-1 4-4 5M5 21a3 3 0 1 1 1-6 4 4 0 0 1 8 0 3 3 0 0 1 0 6Z","Переменная облачность"),
        Some(1..=2)=>("M10 10a5 5 0 1 1 8 5M15 1v2m8 6h-2M9 3l1 1m10 0 1-1M5 21a3 3 0 1 1 1-6 4 4 0 0 1 8 0 3 3 0 0 1 0 6Z","Переменная облачность"),
        Some(3)=>(cloud,"Пасмурно"),
        Some(45..=48)=>("M3 8h14M6 12h15M3 16h14M7 20h12","Туман"),
        Some(71..=77|85..=86)=>("M8 19v.5m4 2v.5m4-3v.5M12 16v.5",if matches!(code.as_i64(),Some(75|86)){"Сильный снег"}else{"Снег"}),
        Some(95..)=>("M13 13l-4 5h5l-3 5","Гроза"),
        Some(_)=>("M9 16l-2 4m6-2-2 4m6-6-2 4",if matches!(code.as_i64(),Some(65|67|82)){"Сильный дождь"}else{"Дождь"}),
        None=>("","—")
    };
    let base = match code.as_i64() {
        Some(3) => "M6 17h11.5",
        Some(49..) => cloud,
        _ => "",
    };
    (
        view! {<svg width="1em" height="1em" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d=base/><path d=path/></svg>},
        label,
    )
}
fn deg(v: &Value) -> String {
    v.as_f64()
        .map(|t| format!("{}°", t.round() as i32))
        .unwrap_or("—".into())
}
fn rain(v: &Value) -> String {
    v.as_f64()
        .map(|n| format!("{n:.1} мм").replace('.', ","))
        .unwrap_or_default()
}
fn time(v: &Value) -> String {
    v.as_str().and_then(|s| s.get(11..16)).unwrap_or("—").into()
}
pub(super) fn forecast(b: Board) -> AnyView {
    let selected = sig::<usize>();
    (move||b.forecast.with(|v|{
        if v["current"].is_null(){
            return view!{<p class="weather-status">{v.as_str().unwrap_or("Загружаем прогноз…").to_owned()}</p>}.into_any()
        }
        let (c,h,d)=(&v["current"],&v["hourly"],&v["daily"]);
        let times=h["time"].as_array();
        let start=c["time"].as_str().and_then(|s|s.get(..13));
        let hour=times.and_then(|ts|ts.iter().position(|v|v.as_str().and_then(|s|s.get(..13))==start)).unwrap_or_default();
        let step = selected.get();
        let day = usize::from(step>0 && h["time"][hour+step].as_str().and_then(|s|s.get(..10))!=c["time"].as_str().and_then(|s|s.get(..10)));
        let mut current = c.clone();
        if step != 0 {
            for key in ["temperature_2m","apparent_temperature","weather_code","is_day","wind_speed_10m","wind_direction_10m","relative_humidity_2m","precipitation"] {
                current[key] = h[key][hour+step].clone();
            }
        }
        let c=&current;
        let (icon,label)=condition(&c["weather_code"],&c["is_day"]);
        let wind=["С","СВ","В","ЮВ","Ю","ЮЗ","З","СЗ"][(c["wind_direction_10m"].as_f64().unwrap_or_default()/45.).round() as usize%8];
        let low=&d["temperature_2m_min"]; let high=&d["temperature_2m_max"];
        let min=(0..8).filter_map(|j|low[j].as_f64()).fold(f64::INFINITY,f64::min);
        let max=(0..8).filter_map(|j|high[j].as_f64()).fold(f64::NEG_INFINITY,f64::max);
        let pos=|n:&Value| ((n.as_f64().unwrap_or(min)-min)/(max-min).max(1.)*100.).clamp(0.,100.);
        view!{<div class="outlook">
        <div class="current">{sky(&c["weather_code"],&c["is_day"])}<small hidden=step==0>{if day==1{"Завтра, "}else{"Сегодня, "}}{time(&h["time"][hour+step])}</small><div><i>{icon}</i>{deg(&c["temperature_2m"])}</div>
        <strong>{label}</strong><small>"Ощущается как "{deg(&c["apparent_temperature"])}" · "{deg(&low[day])}"…"{deg(&high[day])}</small>
        <span>"≋　Ветер"<b>{format!("{} км/ч {wind}",c["wind_speed_10m"])}</b></span>
        <span>"◯　Влажность"<b>{format!("{} %",c["relative_humidity_2m"])}</b></span>
        <span>"☂　Осадки"<b>{rain(&c["precipitation"])}</b></span>
        <small>"↑ "{time(&d["sunrise"][day])}"　↓ "{time(&d["sunset"][day])}</small></div>
        <div class="hours">{(hour..hour+8).map(|j|{
            let source=|key:&str|if j==hour{&v["current"][key]}else{&h[key][j]};
            let (glyph,title)=condition(source("weather_code"),source("is_day"));
            view!{<button class:active=j==hour+step aria-pressed=(j==hour+step).to_string() on:click=move |_|selected.set(j-hour)><small>{if j==hour{"Сейчас".into()}else{time(&h["time"][j])}}</small><i title=title>{glyph}</i><b>{deg(source("temperature_2m"))}</b><small>{if source("precipitation").as_f64().unwrap_or_default()>0.{rain(source("precipitation"))}else{String::new()}}</small></button>}
        }).collect_view()}</div>
        <div class="days">{(0..8).map(|j|{
            let (glyph,title)=condition(&d["weather_code"][j],&Value::Null);
            let weekday=Date::new(&JsValue::from_str(&format!("{}T12:00",d["time"][j].as_str().unwrap_or("")))).get_day();
            let style=format!("left:{}%;right:{}%",pos(&low[j]),100.-pos(&high[j]));
            view!{<div><b>{if j==0{"Сегодня"}else{["Вс","Пн","Вт","Ср","Чт","Пт","Сб"][weekday as usize]}}</b><i title=title>{glyph}</i><small>{deg(&low[j])}</small><div><span style=style></span><b hidden=j!=day style= format!("left:{}%",pos(&c["temperature_2m"]))></b></div><b>{deg(&high[j])}</b><small>{rain(&d["precipitation_sum"][j])}</small></div>}
        }).collect_view()}</div></div>}.into_any()
    })).into_any()
}
