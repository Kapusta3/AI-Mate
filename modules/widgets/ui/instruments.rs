use super::*;

const METRICS: [(&str, &str, &str); 4] = [
    ("cpu", "Процессор", "%"),
    ("ram", "Память", "%"),
    ("gpu", "Видеокарта", "%"),
    ("temp", "Нагрев ГП", "°C"),
];

// The pinned Windows widget receives serialized HTML, including the current value.
pub(super) fn meter(b: Board, key: &'static str) -> impl IntoView {
    let value = move || b.stats.with(|s| s[key].as_u64().unwrap_or_default().min(100));
    view! {<progress class="sensor-meter" aria-hidden="true" max="100" value=value></progress>}
}

pub(super) fn computer(b: Board) -> impl IntoView {
    let selected=sig::<usize>();
    let metric=move||METRICS[selected.get()];
    let value=move|key:&str,unit:&str|b.stats.with(|s|s[key].as_u64().map(|n|format!("{n}{unit}")).unwrap_or_else(||"—".into()));
    let samples=move||b.samples.with(|log|log.iter().filter_map(|s|s[metric().0].as_u64()).collect::<Vec<_>>());
    view!{
        <div class="pc-panel" data-sensor=selected>
            <div class="pc-nav">
            {METRICS.into_iter().enumerate().map(|(i,(key,label,unit))|view!{
                <button class:active=move||selected.get()==i on:click=move |_|selected.set(i)>
                <span>{label}</span><b>{move||value(key,unit)}</b>
                {meter(b,key)}
                </button>
            }).collect_view()}
            </div>
            <div class="pc-detail">
                <div class="row"><strong>{move||metric().1}</strong>
                    <button title="Обновить" disabled=b.sampling on:click=move |_|b.read(6,"")><i>""</i></button>
                </div>
                <b>{move||value(metric().0,metric().2)}</b>
                <small>{move||b.stats.with(|s|{
                    if s[metric().0].is_null(){return "Нет данных датчика".to_owned()}
                    match selected.get(){
                        1=>format!("{:.1} из {:.1} ГБ",s["used"].as_f64().unwrap_or_default(),s["total"].as_f64().unwrap_or_default()),
                        2 if s["vram"].is_number()=>format!("Видеопамять · {} МБ",s["vram"]),
                        3 if s["fan"].is_number()=>format!("Вентилятор · {}%",s["fan"]),
                        3=>"Температура видеокарты".into(),
                        _=>"Текущая нагрузка".into(),
                    }
                })}</small>
                <div class="pc-chart">
                {move||{
                    let data=samples();
                    if data.len()<2{return view!{<small>{if data.is_empty(){"Нет замеров"}else{"Собираем данные…"}}</small>}.into_any()}
                    let high=data.iter().max().copied().unwrap_or(100).max(100);
                    let points=data.iter().enumerate().map(|(j,n)|format!("{},{}",j*400/(data.len()-1),114-n*108/high)).collect::<Vec<_>>().join(" ");
                    view!{<svg viewBox="0 0 400 120" preserveAspectRatio="none">
                        <defs><linearGradient id="pc-fill" x1="0" x2="0" y1="0" y2="1"><stop stop-color="currentColor" stop-opacity=".36"/><stop offset="100%" stop-color="currentColor" stop-opacity="0"/></linearGradient></defs>
                        <polygon fill="url(#pc-fill)" points=format!("0,120 {points} 400,120")/>
                        <polyline fill="none" stroke="currentColor" stroke-width="2.5" stroke-linejoin="round" vector-effect="non-scaling-stroke" points=points/>
                    </svg>}.into_any()
                }}
                </div>
                <div class="pc-summary">{move||{
                    let data=samples();
                    let mean=(!data.is_empty()).then(||data.iter().sum::<u64>()/data.len() as u64);
                    [("Минимум",data.iter().min().copied()),("Среднее",mean),("Пик",data.iter().max().copied())].into_iter().map(|(label,n)|view!{
                        <div><small>{label}</small><b>{n.map(|v|format!("{v}{}",metric().2)).unwrap_or_else(||"—".into())}</b></div>
                    }).collect_view()
                }}</div>
            </div>
        </div>
    }
}

fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    if s>=3600 { format!("{}:{:02}:{:02}",s/3600,s/60%60,s%60) }
    else { format!("{:02}:{:02}",s/60,s%60) }
}

pub(super) fn clock(b: Board, full: bool) -> impl IntoView {
    let minutes=RwSignal::new("10".to_owned());
    let start=move||{
        let Ok(n @ 1..=525600)=minutes.get_untracked().parse::<i64>() else{
            notify("Введите от 1 до 525600 минут".into());return
        };
        b.change(|d|d.timers.push(now()+n*60));
    };
    let hand=move |speed:f64|move||{
        b.tick.get();
        let d=Date::new_0();
        let s=d.get_hours()*3600+d.get_minutes()*60+d.get_seconds();
        format!("rotate({}deg)",s as f64*360./speed)
    };
    view!{
        <div class="clock-shell" class:expanded=full>
            {if full {view!{
                <div class="clock-switch" class:analog=b.analog>
                    {["Цифровые","Стрелочные"].into_iter().enumerate().map(|(i,name)|view!{
                        <button aria-pressed=move||(b.analog.get()==(i==1)).to_string() on:click=move |_|{
                            b.analog.set(i==1);
                            remember("clockStyle",if i==1{"analog"}else{"digital"});
                        }>{name}</button>
                    }).collect_view()}
                </div>
            }.into_any()}else{().into_any()}}
            <div class="clock-face">
            <div class="clock-card" hidden=b.analog>
                <strong>{move||{b.tick.get();clock_text()}}</strong>
                {move||{
                    b.tick.get();let d=Date::new_0();
                    let month=["января","февраля","марта","апреля","мая","июня","июля","августа","сентября","октября","ноября","декабря"][d.get_month() as usize];
                    let weekday=["воскресенье","понедельник","вторник","среда","четверг","пятница","суббота"][d.get_day() as usize];
                    view!{<div><b>{d.get_date()}</b><strong>{month}</strong><small>{weekday}</small></div>}
                }}
            </div>
            <div class="dial" hidden=move||!b.analog.get() aria-label=move||{b.tick.get();clock_text()}>
                {(0..24).step_by(3).map(|h|{
                    let angle=h as f64*std::f64::consts::PI/12.;
                    view!{<b style=format!("left:{}%;top:{}%",50.+39.*angle.sin(),50.-39.*angle.cos())>{format!("{h:02}")}</b>}
                }).collect_view()}
                <span style:transform=hand(86400.)></span><span style:transform=hand(3600.)></span><span style:transform=hand(60.)></span>
            </div>
            </div>
            <small class="clock-caption" hidden=move||!full||!b.analog.get()>{move||{b.tick.get();clock_text()}}</small>
        </div>
        {if full {view!{
            <div class="timers">
                <strong>"Таймер"</strong>
                <div class="presets">{[5,10,15,25,60].into_iter().map(|n|view!{
                    <button class:active=move||minutes.get()==n.to_string() on:click=move |_|minutes.set(n.to_string())>{n}" мин"</button>
                }).collect_view()}</div>
                <form on:submit=move |e|{e.prevent_default();start()}>
                    <label><input aria-label="Минуты" type="number" min="1" max="525600" required prop:value=minutes on:input=move|e|minutes.set(event_target_value(&e))/>"мин"</label>
                    <button class="primary">"Запустить"</button>
                </form>
                <div class="timer-list">
                <small hidden=move||b.data.with(|d|!d.timers.is_empty())>"Нет активных таймеров"</small>
                {move||b.data.with(|d|d.timers.iter().copied().enumerate().map(|(j,t)|view!{
                    <div><i>""</i><b>{move||duration(t-b.tick.get())}</b><button title="Отменить таймер" on:click=move |_|b.change(|d|remove(d,9,j))>"×"</button></div>
                }).collect_view())}
                </div>
            </div>
        }.into_any()}else{().into_any()}}
    }
}
