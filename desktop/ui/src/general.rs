use super::*;

#[component]
pub fn GeneralSettings() -> impl IntoView {
    let u = ui();
    let p = u.prefs;
    let status = sig::<Option<String>>();
    let refresh = move || {
        if u.tab.get_untracked() == 4 && u.category.get_untracked() == 0 {
            spawn_local(async move {
                if let Ok(value) = work::<Option<String>>(op("discord_status")).await {
                    status.set(value);
                }
            });
        }
    };
    Effect::new(move |_| {
        if u.tab.get() == 4 && u.category.get() == 0 { refresh() }
    });
    set_interval(refresh, Duration::from_secs(2));
    view! {
    <div class="general">
    <div class="card glass" id="language">
    <h3><i>""</i>"Язык и интерфейс"</h3>
    <p>"На каком языке я говорю и сколько показывать на страницах настроек."</p>
    <label><div>"Язык"<small>"Перевод интерфейса пока в разработке."</small></div><select disabled><option>"RU  Русский"</option></select></label>
    <label><div>"Формат времени"<small>"Как показывать время в часах. «Автоматически» — по региону системы."</small></div>
    <select prop:value=move||p.get().general.clock on:change=move|e|p.update(|v|v.general.clock=event_target_value(&e))><option value="">"Автоматически"</option><option value="24">"24 часа"</option><option value="12">"12 часов"</option></select></label>
    <label><div>"Первый день недели"<small>"С какого дня начинается неделя в календаре. «Автоматически» — по региону системы."</small></div>
    <select prop:value=move||p.get().general.week on:change=move|e|p.update(|v|v.general.week=event_target_value(&e))><option value="">"Автоматически"</option><option value="1">"Понедельник"</option><option value="0">"Воскресенье"</option><option value="6">"Суббота"</option></select></label>
    <label><div>"Скрывать дополнительные настройки"<small>"Спрятать редкие параметры под полосой «Расширенные настройки». Их можно открыть в один клик."</small></div>
    <input type="checkbox" prop:checked=move||!p.get().general.expanded on:change=move|e|p.update(|v|v.general.expanded=!event_target_checked(&e))/></label></div>
    <div class="card glass" id="startup"><h3><i>""</i>"Запуск и система"</h3>
    <p>"Как запускается AI Mate, что делает закрытие окна и какую видеокарту использует интерфейс."</p>
    <label><div>"Запуск с Windows"<small>"Я буду запускаться вместе с Windows."</small></div><input type="checkbox" prop:checked=move||p.get().auto on:change=move|e|p.update(|v|v.auto=event_target_checked(&e))/></label>
    <label><div>"Запуск в свёрнутом виде"<small>"При входе в Windows я запущусь в трее."</small></div><input type="checkbox" prop:checked=move||p.get().general.minimized on:change=move|e|p.update(|v|v.general.minimized=event_target_checked(&e))/></label>
    <label><div>"Сворачивать в трей"<small>"Я останусь в трее, когда ты закроешь окно."</small></div><input type="checkbox" prop:checked=move||p.get().close==0 on:change=move|e|p.update(|v|v.close=if event_target_checked(&e){0}else{1})/></label>
    <label><div>"Использовать дискретную видеокарту"<small>"Запросить высокую производительность для интерфейса при следующем запуске. Может сократить время работы от батареи."</small></div><input type="checkbox" prop:checked=move||p.get().general.discrete on:change=move|e|p.update(|v|v.general.discrete=event_target_checked(&e))/></label></div>
    <div class="card glass" id="browser"><h3><i>""</i>"Браузер и приложения"</h3>
    <label><div>"Браузер"<small>"Браузер для открытия ссылок из приложения."</small></div><select prop:value=move||p.get().general.browser on:change=move|e|p.update(|v|v.general.browser=event_target_value(&e))>
    <option value="">"Системный по умолчанию"</option><option>"Microsoft Edge"</option><option>"Google Chrome"</option><option>"Firefox"</option></select></label>
    <label><div>"Выводить открываемые приложения на передний план"<small>"Открывать ссылки в активном окне, если браузер поддерживает этот режим."</small></div>
    <input type="checkbox" prop:checked=move||!p.get().general.background on:change=move|e|p.update(|v|v.general.background=!event_target_checked(&e))/></label>
    <label><div>"Выводить поверх полноэкранных игр и видео"<small>"Разрешить открытие на переднем плане в полноэкранном режиме."</small></div>
    <input type="checkbox" prop:checked=move||p.get().general.fullscreen on:change=move|e|p.update(|v|v.general.fullscreen=event_target_checked(&e))/></label></div>
    <div class="card glass" id="discord"><h3><i>""</i>"Discord"</h3>
    <label><div>"Показывать AI Mate в статусе Discord"<small>"В профиле могут быть видны название AI Mate и время работы. Содержимое чата не передаётся."</small></div>
    <input type="checkbox" prop:checked=move||p.get().general.discord on:change=move|e|p.update(|v|v.general.discord=event_target_checked(&e))/></label>
    <small role="status">{move||match (p.with(|v|v.general.discord),status.get()) {
        (true,Some(s))=>s,
        (false,None)=>String::new(),
        _=>"Нажми «Сохранить», чтобы применить изменение.".into()
    }}</small>
    </div>
    </div>}
}
