use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Allow,
    Ask,
    Deny,
}
use Access::*;

pub use super::activity::ApprovalMode;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    // Chosen in the composer for this conversation, never saved in global preferences.
    #[serde(skip)]
    pub mode: ApprovalMode,
    pub disabled: bool,
    pub rules: std::collections::BTreeMap<String, Access>,
    pub mcp: String,
    pub search_provider: String,
    pub full_catalog: bool,
}
pub struct Tool {
    pub key: &'static str,
    pub group: usize,
    pub title: &'static str,
    pub hint: &'static str,
    pub argument: &'static str,
    pub format: &'static str,
    pub default: Access,
}
impl Tool {
    pub fn sensitive(&self) -> bool {
        matches!(
            self.key,
            "computer"
                | "screen"
                | "mcp"
                | "open_url"
                | "launch_app"
                | "edit_item"
                | "delete_item"
                | "write_file"
        )
    }
    pub fn access(&self, p: &Permissions) -> Access {
        match p.rules.get(self.key).copied().unwrap_or(self.default) {
            Allow if self.sensitive() => Ask,
            mode => mode,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn decision(&self, p: &Permissions) -> Access {
        let saved = self.access(p);
        if p.disabled || p.rules.get(self.key) == Some(&Deny) {
            return Deny;
        }
        match p.mode {
            ApprovalMode::Full if saved != Deny => Allow,
            _ if saved == Deny => Deny,
            ApprovalMode::Request
                if matches!(
                    self.key,
                    "search_web" | "read_page" | "weather" | "rates" | "play_music" | "open_url"
                ) =>
            {
                Ask
            }
            ApprovalMode::Auto
                if !self.sensitive()
                    && !p.rules.contains_key(self.key)
                    && matches!(
                        self.key,
                        "timer"
                            | "remind"
                            | "media"
                            | "volume"
                            | "launch"
                            | "list_apps"
                            | "focus_window"
                            | "add_note"
                            | "add_task"
                            | "add_event"
                            | "find_files"
                            | "list_directory"
                            | "read_file"
                            | "grep_files"
                    ) =>
            {
                Allow
            }
            _ => saved,
        }
    }
}
pub const GROUPS: [&str; 9] = [
    "Интернет",
    "Справка и расчёты",
    "Личные данные",
    "Рабочий стол",
    "Персонаж",
    "Расширения",
    "Музыка",
    "Заметки, задачи и календарь",
    "Система",
];
macro_rules! catalog {
    ($(($group:literal,$key:literal,$title:literal,$hint:literal,$argument:literal,$format:literal,$default:ident)),* $(,)?)=>{
        pub static CATALOG:&[Tool]=&[$(Tool{key:$key,group:$group,title:$title,hint:$hint,argument:$argument,format:$format,default:$default}),*];
    }
}
catalog![
    (0,"search_web","Веб-поиск","Искать актуальные сведения и ссылки в интернете.","query","Поисковый запрос без личных данных",Allow),
    (0,"read_page","Чтение страниц","Загружать текст публичных страниц по ссылке.","url","Полный HTTPS-адрес",Allow),
    (1,"calculate","Калькулятор","Вычислять выражения, проценты и степени.","expression","Арифметика + - * / % (остаток) ^, скобки и точка",Allow),
    (1,"clock","Дата и время","Узнавать местное время и время в других городах.","zone","local или часовой пояс IANA, например Europe/Moscow",Allow),
    (1,"weather","Погода","Узнавать прогноз по названию города.","city","Название города",Allow),
    (1,"rates","Курсы валют","Проверять курсы валют и криптовалют по данным ЦБ и Coinbase.","pair","Два кода через /, например USD/RUB",Allow),
    (2,"recall","Поиск в памяти","Искать в графе, если память и история включены.","query","Тема поиска в памяти",Ask),
    (2,"find_files","Поиск файлов","Искать по имени в индексе выбранной папки.","query","Часть имени файла",Ask),
    (2,"read_file","Чтение файлов","Читать текст из папки поиска с учётом исключений.","path","Путь к текстовому файлу из результатов поиска",Ask),
    (2,"screen","Снимок экрана","Отправить модели снимок основного экрана.","","",Ask),
    (3,"timer","Таймер","Добавлять таймеры в виджет рабочего стола.","seconds","Длительность в секундах, целое число в строке",Ask),
    (3,"remind","Напоминания","Создавать разовые напоминания по местному времени.","reminder","YYYY-MM-DD HH:MM текст. Сначала узнай местное время через clock.",Ask),
    (6,"media","Текущий трек","Узнать трек или управлять уже запущенным плеером Windows. Для выбора песни есть play_music.","action","status, resume, pause, stop, next или prev",Ask),
    (6,"play_music","Яндекс Музыка","Открыть Яндекс Музыку и включить трек из раздела «Моя музыка». Нужен вход в приложение Windows.","query","Название или исполнитель, либо any для любого трека",Ask),
    (6,"music_library","Моя музыка","Найти треки в коллекции приложения Яндекс Музыка.","query","Название или исполнитель, либо list",Ask),
    (6,"volume","Громкость","Изменить громкость вывода Windows.","percent","Целое от 0 до 100",Ask),
    (8,"system_stats","Нагрузка системы","Узнать загрузку процессора и оперативной памяти.","","",Allow),
    (8,"list_apps","Поиск приложений","Искать установленные программы в меню «Пуск».","query","Часть названия программы",Ask),
    (8,"launch_app","Установленные приложения","Открыть установленную программу по точному названию из меню «Пуск».","name","Название без пути и аргументов",Ask),
    (8,"list_windows","Окна","Получить заголовки видимых окон Windows.","","",Ask),
    (8,"focus_window","Переключение окон","Переключиться на открытое окно.","title","Однозначная часть заголовка",Ask),
    (8,"open_url","Открытие сайта","Открыть публичную HTTPS-ссылку в браузере.","url","Полный адрес HTTPS",Ask),
    (7,"list_items","Просмотр записей","Просматривать заметки, задачи, события, напоминания и таймеры виджетов.","kind","notes, tasks, events, reminders или timers",Ask),
    (7,"add_note","Новая заметка","Сохранить текст в заметках.","text","Текст заметки",Ask),
    (7,"add_task","Новая задача","Добавить задачу в основной список.","text","Текст задачи",Ask),
    (7,"add_event","Событие календаря","Создать событие на выбранный день.","event","YYYY-MM-DD название события",Ask),
    (7,"edit_item","Изменение записей","Изменить запись по номеру из list_items. Для задачи можно указать done или todo.","item","Вид, номер и новый текст, например tasks 1 done или notes 1 Текст. Для events и reminders укажи дату как при создании.",Ask),
    (7,"delete_item","Удаление записей","Удалить одну запись из виджета по номеру из list_items.","item","Например notes 1 или timers 2",Ask),
    (2,"list_directory","Содержимое папки","Показать файлы и подпапки в разрешённой папке.","path","Относительный путь или точка для корня",Ask),
    (2,"grep_files","Поиск текста","Найти строки в текстовых файлах разрешённой папки.","query","Фраза без регулярных выражений",Ask),
    (2,"write_file","Новый текстовый файл","Создать новый .txt или .md в папке поиска без перезаписи.","file","Имя файла и текст через |, например notes.txt|Мой текст",Ask),
    (3,"launch","Запуск программ","Открывать Блокнот, Калькулятор, Проводник и Paint.","app","notepad, calculator, explorer или paint",Ask),
    (3,"computer","Мышь и клавиатура","Клик, прокрутка, клавиша или ввод текста в активном окне.","action","click X Y или right X Y (пиксели снимка), scroll N (−10..10), type ТЕКСТ, key enter|escape|tab|backspace|up|down|left|right. Только по просьбе пользователя.",Ask),
    (4,"emotion","Эмоции","Менять выражение лица видимого персонажа на пару секунд.","expression","happy, sad, angry, surprised или relaxed",Allow),
    (4,"animation","Анимации","Проигрывать установленные движения персонажа.","clip","list для списка или точное имя из списка",Allow),
    (5,"mcp","Локальный MCP-сервер","Вызывать инструменты доверенного локального сервера с подтверждением.","request","list для списка или JSON-строка вида {\"name\":\"...\",\"arguments\":{}}",Deny),
];
