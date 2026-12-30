use super::*;

pub fn icon(path: &'static str) -> impl IntoView {
    view! {
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
            stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d=path/>
        </svg>
    }
}

fn compact(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    let (unit, suffix) = if n < 1_000_000 { (1000., "тыс.") } else { (1_000_000., "млн") };
    let value = format!("{:.1}", n as f64 / unit);
    format!("{} {suffix}", value.trim_end_matches(".0").replace('.', ","))
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut result = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            result.push('\u{a0}');
        }
        result.push(digit);
    }
    result
}

pub fn usage(stats: TokenUsage, index: usize) -> impl IntoView {
    let id = format!("usage-{index}");
    let metric = |name, count: Option<u64>| {
        count.map(|n| view! {<span>{format!("{name}: {}", grouped(n))}</span>})
    };
    view! {
        <span class="usage" tabindex="0" role="group" aria-label="Расход токенов" aria-describedby=id.clone()>
            {stats.input_tokens.map(|n|view!{<span>"↑"{compact(n)}</span>})}
            {stats.total.map(|n|view!{<span>"↓"{compact(n)}</span>})}
            <span id=id.clone() class="usage-tip" role="tooltip" popover="manual">
                <span>"Расход токенов"</span>" "{metric("Отправлено",stats.input_tokens)}
                {metric("Сгенерировано",stats.total)}" "{metric("Из кэша",stats.cached_tokens)}
                {metric("Контекст в конце хода",stats.context_tokens)}
                {metric("Запросов к модели",stats.model_requests)}
            </span>
        </span>
    }
}

pub fn menu(answer: Sig<String>, choosing: Sig<bool>) -> impl IntoView {
    let u = ui();
    let save = move |list| {
        if let Some(board) = u.board.get_untracked() {
            board.save_reply(answer.get_untracked(), list);
        } else {
            notify("Задачи и заметки пока недоступны".into());
        }
    };
    view! {
        <div id="reply-menu" popover="auto" role="group" aria-label="Действия с ответом">
            <div hidden=choosing>
                <button class="add-task" on:click=move |_|choosing.set(true)>
                    {icon("M8 3h8q5 0 5 5v8q0 5-5 5H8q-5 0-5-5V8q0-5 5-5Z M6 9l1.5 1.5L10 7.5 M13 9h4 M6 15l1.5 1.5L10 13.5 M13 15h4")}
                    "Добавить в задачи"
                </button>
                <button popovertarget="reply-menu" popovertargetaction="hide" on:click=move |_|save(None)>
                    {icon("M9 3h9a3 3 0 0 1 3 3v8l-5 5H9a3 3 0 0 1-3-3V6a3 3 0 0 1 3-3Z M16 19v-3a2 2 0 0 1 2-2h3 M3 8l-1 10a3 3 0 0 0 3 3l7 1 M10 8h7 M10 12h4")}
                    "Сохранить в заметки"
                </button>
            </div>
            <div hidden=move||!choosing.get()>
                <button class="task-back" on:click=move |_|choosing.set(false)>"Списки задач"</button>
                {move||if choosing.get() {
                    u.board.get().map(|b|b.task_lists()).unwrap_or_default()
                } else {Vec::new()}.into_iter().enumerate().map(|(i,name)|view!{
                    <button popovertarget="reply-menu" popovertargetaction="hide"
                        on:click=move |_|save(Some(i))>{name}</button>
                }).collect_view()}
            </div>
        </div>
    }
}
