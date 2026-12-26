# Ревизия AI Mate от 26 декабря 2026 года

После ревизии удалён 21 старый бинарный файл из таблицы кандидатов, всего 683 883 949 байт. Снимки исходников, сцен, модов и профили сохранены. Затем старый клиент Iced, его зависимости и скрипт сборки удалены. Общие модули перенесены в `core/`, обработчик трея — в `desktop/src/`. Ниже описано состояние до переноса. Актуальные команды приведены в [README](../README.md).

Снимок до пересборки Tauri. Сравнение по SHA-256 охватывает файлы от 1000 байт вне кэшей сборки, Git, зависимостей Node и локальных установок Cargo и Rustup. Размеры округлены. Совпадение содержимого само по себе не означает, что путь можно убрать.

## Какой код нужен

Основной клиент Tauri собирается через `desktop/preview.ps1`. Его интерфейс лежит в `desktop/ui`, серверная часть в `desktop/src`. Старый интерфейс Iced до сих пор собирается через корневой `build.ps1`, а `run.ps1` запускает эту сборку. Корневого `AI-Mate.exe` на момент проверки нет.

| Часть | Назначение |
|---|---|
| `src/main.rs`, `src/app.rs`, `src/app/`, `src/theme.rs`, `src/navigation.rs`, `src/connection.rs` | Точка входа и интерфейс Iced |
| `src/avatar.rs`, `src/scene_watch.rs`, `src/connections.rs`, `src/portrait.rs`, `src/tray.rs` | Интеграция Iced с общими модулями |
| `src/autostart.rs`, `src/scene.rs`, `src/native_tray.rs`, `src/portrait_pixels.rs` | Запуск, редактор, трей и портреты для обоих клиентов |
| `src/codex_session.rs`, `src/profiles.rs`, `src/core.rs`, `src/feeds.rs`, `src/history.rs`, `src/protocol.rs`, `src/provider.rs`, `src/secret.rs` | Tauri подключает напрямую из корневого дерева |
| `Cargo.toml`, `Cargo.lock`, `tests/` в корне | Сборка и тестирование старого клиента. Перед выводом Iced из эксплуатации перенести полезные проверки ядра |

## Кандидаты на отдельную чистку

| Расположение | МиБ | Что проверить |
|---|---:|---|
| `target/debug/ai-mate-client-*.exe` | 182 | Шесть промежуточных версий Iced. Текущий `ai-mate-client.exe` сюда не входит |
| `target/AI-Mate.previous.bak`, `target/release/{ai-mate-client.running,pre-desktop}.bak` | 96 | Три старые сборки для отката |
| `target/chat-smoke/app/mate-desktop.exe` и два EXE в `.tools/qa-desktop/` | 221 | Тестовые сборки Tauri. Сохранить базы, профили, скрипты и тестовые данные отдельно |
| `VRM-editor/target/` | 154 | Девять старых бинарников. Три в корне (ears-v1, pre-ears, pre-pause), четыре в каталогах pre-*, ещё два в release (nostalgia и previous-optimization). Уточнить ценность версии nostalgia |

Эти файлы занимают около 650 МиБ. Это оценка по размерам файлов, без гарантии такого же прироста свободного места. Обычные debug и release сборки Iced занимают дополнительно около 110 МиБ. Они пригодятся, пока решение о судьбе Iced не принято.

При ревизии Cargo выявил неиспользуемую зависимость `tauri-plugin-updater`. Плагин не был зарегистрирован в оболочке. Зависимость удалена из `desktop/Cargo.toml`, список пакетов в `desktop/Cargo.lock` обновлён.

## Точные совпадения

- До обновления `mate-desktop.exe` в корне и `desktop/target/debug/mate-desktop.exe` совпадали (72,7 МиБ каждый). Первый запускает пользователь, второй создаёт сборка.
- `VRM-editor/target/optimized/release/ai-mate.exe` совпадает с `VRM-editor/target/release/ai-mate.exe` (17,2 МиБ). Второй нужен клиенту и `start-hidden.vbs`.
- `WebView2Loader.dll` в сборке и двух тестовых каталогах совпадает. Библиотека может понадобиться рядом с каждым EXE.
- В `desktop/ui/dist` и `desktop/ui/target/wasm-bindgen/debug` совпадают WASM и JS. Это этапы одной сборки.
- `.tools/qa-desktop/check.png` совпадает с `docs/preview/preview-Welcome-1040.png`. Тест `mock.cjs` читает первый файл.
- `Seated Tuck Hair.anim` одинаков в модах `double-click-reaction` и `sit-on-edge`. Оставить оба для самостоятельной работы модов.
- `VRM-editor/target/call.py` совпадает с `mods/double-click-reaction/main.py` внутри редактора. Старый `pre-perch-*/idle-variations/plugin.json` совпадает с текущим манифестом этого мода.

## Сохранить до появления истории версий

В `VRM-editor/target/before-astra-*`, `pre-hair-*`, `pre-perch-*`, `pre-timeline` и `pre-touch-*` лежат снимки сцен, исходников и модов. В самом `target` также есть версии `secondary-*.rs` и вспомогательные скрипты. Эти каталоги исключены из Git, и их можно потерять при полной очистке Cargo. Перед такой очисткой вынести ценные снимки из каталогов сборки.

Сборка `VRM-editor/target/windows-package` используется в `build-windows.ps1`. Архив в `VRM-editor/dist` является отдельным дистрибутивом. В ходе ревизии старые файлы не удалялись.
