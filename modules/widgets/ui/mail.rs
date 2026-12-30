use super::*;

const PROVIDERS: [(&str, &str, &str); 2] = [
    ("gmail", "Gmail", "Google"),
    ("outlook", "Outlook", "Microsoft"),
];

fn launch(u: Ui, provider: usize, folder: &str) {
    u.run(Input { text: folder.into(), ..op(PROVIDERS[provider].0) });
}

fn logo(provider: usize) -> impl IntoView {
    view! {
        <span class="mail-logo" class:blue=provider==1>
            <svg viewBox="0 0 32 26" width="32" height="26" fill="none" aria-hidden="true">
                <rect x="2" y="3" width="28" height="20" rx="5" fill="white" fill-opacity=".92"/>
                <path d="M3 6l11 8q2 1.5 4 0L29 6" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"/>
            </svg>
        </span>
    }
}

pub(super) fn tile() -> impl IntoView {
    let u=ui();
    view! {
        <div class="mail-shortcuts">
        {PROVIDERS.into_iter().enumerate().map(|(i,(_,name,_))|view!{
            <div class="mail-account">
                <button title=format!("Открыть {name}") on:click=move|e|{e.stop_propagation();launch(u,i,"inbox")}>
                    {logo(i)}<strong>{name}</strong><small>"Входящие ↗"</small>
                </button>
                <button class="write-mail" title=format!("Написать в {name}") on:click=move|e|{e.stop_propagation();launch(u,i,"compose")}>
                    <i>""</i><span>"Написать"</span>
                </button>
            </div>
        }).collect_view()}
        </div>
    }
}

pub(super) fn panel() -> impl IntoView {
    let u=ui();
    view! {
        <div class="mail-panel">
        {PROVIDERS.into_iter().enumerate().map(|(i,(_,name,company))|view!{
            <div class="mail-service">
                <div>{logo(i)}<div><strong>{name}</strong><small>{company}</small></div></div>
                <button class="write-mail" on:click=move |_|launch(u,i,"compose")><i>""</i>"Написать письмо"</button>
                {[("inbox","Входящие",""),("drafts","Черновики",""),("sent","Отправленные","")].into_iter().map(|(key,label,glyph)|view!{
                    <button on:click=move |_|launch(u,i,key)><i>{glyph}</i>{label}<span>"↗"</span></button>
                }).collect_view()}
            </div>
        }).collect_view()}
        </div>
        <small class="mail-info">"Папки и редактор писем открываются в браузере. AI Mate не читает вашу почту."</small>
    }
}
