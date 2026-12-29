use super::*;

#[derive(Clone, Copy)]
pub struct Updates {
    data: Sig<(String, bool, String)>,
    pending: Sig<bool>,
}
impl Updates {
    pub fn start() -> Self {
        let this = Self {
            data: sig(),
            pending: sig(),
        };
        this.request("startup");
        set_interval(
            move || {
                if this.running() {
                    this.request("status")
                }
            },
            Duration::from_millis(650),
        );
        this
    }
    fn request(self, action: &'static str) {
        if self.pending.get_untracked() {
            return;
        }
        self.pending.set(true);
        spawn_local(async move {
            match call("updates", op(action)).await {
                Ok(data) => self.data.set(data),
                Err(e) => {
                    self.data.update(|d| d.2 = "ERROR".into());
                    notify(e)
                }
            }
            self.pending.set(false)
        });
    }
    fn phase(self) -> String {
        self.data
            .with(|d| d.2.split_whitespace().next().unwrap_or("").into())
    }
    fn running(self) -> bool {
        matches!(
            self.phase().as_str(),
            "CHECK" | "DOWNLOAD" | "VERIFY" | "PREPARE"
        )
    }
    pub fn footer(self) -> String {
        match self.phase().as_str() {
            "READY" => "Установить".into(),
            "DOWNLOAD" => format!("↓ {}", self.amount()),
            "VERIFY" => "Проверка…".into(),
            "PREPARE" => "Установка…".into(),
            _ => self.data.with(|d| {
                if d.0.is_empty() {
                    String::new()
                } else {
                    format!("v{}", d.0)
                }
            }),
        }
    }
    fn progress(self) -> (f64, f64) {
        self.data.with(|d| {
            let mut parts = d.2.split_whitespace().skip(2);
            let mut number = || parts.next().and_then(|v| v.parse().ok()).unwrap_or(0.);
            (number(), number())
        })
    }
    fn percent(self) -> Option<f64> {
        let (done, total) = self.progress();
        (total > 0.).then(|| (100. * done / total).clamp(0., 100.))
    }
    fn amount(self) -> String {
        if let Some(percent) = self.percent() {
            format!("{percent:.0}%")
        } else {
            format!("{:.1} МБ", self.progress().0 / 1048576.)
        }
    }
    fn description(self) -> String {
        let version = self
            .data
            .with(|d| d.2.split_whitespace().nth(1).unwrap_or("").to_owned());
        match self.phase().as_str() {
            "CHECK" => "Ищем обновления…".into(),
            "DOWNLOAD" => format!("Скачиваем версию {version} · {}", self.amount()),
            "VERIFY" => format!("Проверяем и распаковываем {version}…"),
            "READY" if version == "EDITOR" => "Закройте редактор VRM и повторите установку".into(),
            "READY" if version == "OVERLAY" => self.data.with(|d| {
                let reason = d.2.strip_prefix("READY OVERLAY ").unwrap_or("Оверлей ещё работает");
                format!("{reason}. Повторите установку. Архив сохранён.")
            }),
            "READY" => format!("Версия {version} готова к установке"),
            "PREPARE" => "Готовимся к перезапуску…".into(),
            "CURRENT" => "Установлена последняя версия".into(),
            "ERROR" => "Не удалось обновить приложение. Повторите попытку.".into(),
            "DISABLED" => "В этой сборке обновления отключены".into(),
            _ => "Обновления".into(),
        }
    }
}

#[component]
pub fn UpdateCard() -> impl IntoView {
    let u = ui();
    let a = u.updates;
    let phase = Memo::new(move |_| {
        if a.data.with(|d| d.2 == "READY EDITOR" || d.2.starts_with("READY OVERLAY")) {
            "EDITOR".into()
        } else {
            a.phase()
        }
    });
    view! {
        <div class="card glass update-card" data-phase=move||phase.get() hidden=move||u.category.get()!=5>
            <h3><span class="update-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <path class="update-sync" d="M20 10a8.2 8.2 0 0 0-14-4L4 8m0-5v5h5M4 14a8.2 8.2 0 0 0 14 4l2-2m0 5v-5h-5"/>
                    <path class="update-download" d="M12 3v12m-5-5 5 5 5-5M4 16v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>
                    <path class="update-ok" d="m4 12 5 5L20 6" pathLength="1"/>
                    <path class="update-warning" d="M12 5v9m0 4v.5"/>
                </svg>
            </span>"AI Mate"<small>{move||a.data.with(|d|d.0.clone())}</small></h3>
            <div class="row"><strong role="status">{move||a.description()}</strong>
            <button class="primary" hidden=move||a.phase()=="DISABLED" disabled=move||a.running()||a.pending.get()||u.busy.get()
                on:click=move |_|a.request(if a.phase()=="READY"{"install"}else{"check"})>
                {move||if a.phase()=="READY"{"Установить и перезапустить"}else{"Проверить обновления"}}
            </button></div>
            <div class="update-meter" role="progressbar" aria-label="Обновление" hidden=move||!a.running()
                aria-valuenow=move||a.percent().map(|p|format!("{p:.0}"))
                class:unknown=move||a.percent().is_none()>
                <div style:width=move||format!("{}%",a.percent().unwrap_or(100.))></div>
            </div>
            <label class="row" hidden=move||a.phase()=="DISABLED"><div>"Автообновление"<small>"Проверять и скачивать при запуске. Вы сами выбираете время перезапуска."</small></div>
            <input type="checkbox" prop:checked=move||a.data.with(|d|d.1) disabled=move||a.pending.get() on:change=move |_|a.request("toggle")/></label>
        </div>
    }
}
