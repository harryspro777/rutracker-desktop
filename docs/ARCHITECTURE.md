# Архитектура RuTracker Desktop

Документ описывает устройство проекта, потоки данных, парсинг RuTracker,
темизацию, безопасность и тестовую стратегию. Рассчитан на разработчика,
который продолжает проект после `0.1.0`.

## 1. Общая схема

```
┌──────────────────────────────────────────────────────────────────┐
│                        WebView (ui/)                             │
│  index.html · styles.css · app.js                                │
│  MD3-компоненты, состояние экранов, localStorage-история         │
│  window.__TAURI__.core.invoke(...) / event.listen(...)           │
└───────────────────────────────┬──────────────────────────────────┘
                                │ Tauri IPC (JSON, camelCase)
┌───────────────────────────────▼──────────────────────────────────┐
│                     src-tauri (Rust shell)                       │
│  state.rs     AppState: конфиг, клиент, тема, сессия, категории   │
│  commands.rs  20 команд, sanitize, xdg-open, сохранение настроек │
│  external_browser.rs  Firefox-профили, cookies.sqlite, запуск    │
│  error.rs     AppError { code, message }                         │
│  lib.rs       bootstrap, watcher, жизненный цикл, логирование    │
└───────────┬──────────────────────┬──────────────────────┬────────┘
            │                      │                      │
┌───────────▼──────────┐ ┌─────────▼─────────┐ ┌──────────▼────────┐
│ rutracker-client     │ │ rutracker-theme   │ │ rutracker-core    │
│ reqwest + scraper    │ │ Noctalia/Matugen  │ │ config, paths,    │
│ cp1251, bencode      │ │ GTK/pywal, notify │ │ secrets, errors   │
│ qBittorrent/Trans.   │ │ MD3 token resolve │ │                   │
└───────────┬──────────┘ └─────────┬─────────┘ └──────────┬────────┘
            │                      │                      │
      rutracker.org          ~/.config/noctalia      ~/.config/...
                             ~/.cache/matugen        keyring / AES
```

Ключевое решение — **Tauri 2 + статический frontend**. Это даёт полный контроль
над CSS-переменными MD3, мгновенную смену темы и отсутствие Node.js/сборщика:
`ui/` встраивается в бинарник через `tauri::generate_context!`.

## 2. Workspace

| Crate | Ответственность | Ключевые файлы |
| --- | --- | --- |
| `rutracker-core` | `AppConfig`, XDG-пути, атомарная запись, `SecretStore`, `CoreError` | `config.rs`, `paths.rs`, `secrets.rs` |
| `rutracker-client` | HTTP-клиент RuTracker, декодирование, парсинг, bencode, qBittorrent/Transmission | `client.rs`, `parse.rs`, `decode.rs`, `bencode.rs`, `torrent_client.rs` |
| `rutracker-theme` | Поиск источников палитры, парсеры, MD3-токены, `notify`-watcher | `loader.rs`, `sources.rs`, `palette.rs`, `tokens.rs`, `watch.rs` |
| `rutracker-desktop` (`src-tauri`) | Tauri-команды, состояние, окно, события, вход через Firefox | `commands.rs`, `state.rs`, `external_browser.rs`, `lib.rs` |

Зависимости фиксируются в корневом `Cargo.toml` (`workspace.dependencies`),
версии — в `Cargo.lock`. Релизный профиль: `lto = "thin"`, `opt-level = "s"`,
`strip = true`.

## 3. Запуск и жизненный цикл

1. `init_logging()` настраивает `tracing` (`RUST_LOG`, по умолчанию `info`).
2. `AppPaths::discover("rutracker-desktop")` создаёт XDG-каталоги с правами
   `0700`.
3. `load_config_lenient()` читает `config.json`; при ошибке переименовывает
   повреждённый файл в `config.json.broken` и возвращает defaults + notice.
4. `ThemeLoader` находит палитру и строит `ThemeSnapshot`.
5. `AppState::new()`:
   - инициализирует `SecretStore` (keyring + AES fallback);
   - расшифровывает `cookies.enc`, строит `RtClient` с cookie jar и прокси;
   - определяет наличие сессии по cookie `bb_session`.
6. Tauri строит окно, `setup` запускает watcher темы. В debug-сборке доступны
   автоматические smoke-hooks (`RUTRACKER_IMPORT_SESSION`,
   `RUTRACKER_SMOKE_SEARCH`, `RUTRACKER_SMOKE_DOWNLOAD`); в release они
   выключены на этапе компиляции.
7. На `RunEvent::Exit` watcher останавливается, cookie jar шифруется и
   сохраняется.

Frontend при загрузке вызывает `bootstrap()` и получает одним ответом конфиг,
тему, сессию, кэш категорий, версию, имя пользователя и notice. Это уменьшает
мигание интерфейса и число IPC-вызовов.

## 4. Tauri-команды

Все аргументы и результаты сериализуются в camelCase. Ошибки — `AppError`
с полями `code` и `message`; `code` стабилен для обработки в UI.

| Команда | Аргументы | Результат / назначение |
| --- | --- | --- |
| `bootstrap` | — | конфиг, тема, сессия, категории, версия, username, notice |
| `login` | `username`, `password`, `captcha?` | запасной вход по логину/паролю; `LoginOutcome` |
| `browser_login` | — | открывает Firefox, следит за `cookies.sqlite` и импортирует сессию |
| `import_firefox_session` | — | разовый импорт уже существующей сессии Firefox |
| `cancel_browser_login` | — | отменяет ожидание входа через Firefox |
| `logout` | — | очищает cookies и username, возвращает `SessionStatus` |
| `check_session` | — | проверяет `bb_session` на сервере |
| `search` | `query: SearchQuery` | `SearchPage` с элементами и пагинацией |
| `get_topic` | `id`, `page?` | `TopicDetail` с описанием, медиа, комментариями |
| `get_torrent_files` | `id` | `TorrentListing` из bencode |
| `download_torrent` | `id`, `title?` | сохраняет `.torrent` в папку загрузок без запуска браузера |
| `send_torrent` | `id`, `title?` | отправляет файл в qBittorrent/Transmission |
| `open_magnet` | `magnet` | проверяет схему `magnet:` и вызывает `xdg-open` |
| `open_url` | `url` | открывает только `http(s)` в системном браузере |
| `open_path` | `path` | открывает существующий файл/папку |
| `get_categories` | `refresh?` | кэш форумов или парсинг `index.php` |
| `save_settings` | `config`, `proxyPassword?`, `torrentPassword?` | валидирует, сохраняет, пересоздаёт клиент и тему |
| `test_torrent_client` | `config`, `password?` | проверка соединения с WebUI/RPC |
| `refresh_theme` | — | принудительная перезагрузка палитры |
| `open_download_dir` | — | создаёт и открывает папку загрузок |

Событие `theme-changed` отправляет `ThemeSnapshot` в WebView при изменении
файлов темы.

### Секреты в настройках

`save_settings` использует `Option<String>`:

- `None` — сохранить текущий секрет;
- пустая строка — удалить секрет;
- непустая строка — записать новый.

Прокси-пароль удаляется, если прокси выключен или у него нет имени
пользователя. Пароль torrent-клиента удаляется, если выбран режим `none`.

## 5. Сетевой слой и парсинг

### 5.1 Клиент

`RtClient` содержит `reqwest::Client` с:
- `cookie_provider` на базе `cookie_store` + `reqwest_cookie_store`;
- rustls, HTTP/2, gzip/brotli/deflate;
- опциональным прокси: `http`, `https` (TLS-прокси, CONNECT внутри TLS),
  `socks5`, `socks5h`; пароль подставляется из `SecretStore`;
- таймаутами и User-Agent браузера.

`ProxyKind::Https` повторяет схему официального расширения RuTracker: пресет в
настройках выставляет `ps1.blockme.site:443` и `https://rutracker.org`.
Прокси действует только на `reqwest::Client` приложения. Запросы к форуму идут
на `{base_url}/forum/`. Прокси-пароль никогда не попадает в `config.json`.

### 5.2 Кодировка

RuoTracker отдаёт **windows-1251**. `decode.rs`:

1. проверяет BOM;
2. читает `charset` из `Content-Type`;
3. ищет `<meta charset>` в первых 8 КиБ;
4. использует `WINDOWS_1251` как fallback.

Формы (`tracker.php`, `login.php`) кодируются в cp1251 вручную
(`encode_cp1251_form`), иначе русский запрос превращается в мусор.

### 5.3 Поиск

`POST /forum/tracker.php` с полями:

| Поле | Значение |
| --- | --- |
| `f[]` | ID форумов, `-1` — все |
| `nm` | поисковый запрос |
| `o` | поле сортировки (`1` дата, `2` название, `4` скачивания, `7` размер, `10` сиды, `11` личи) |
| `s` | направление (`1` asc, `2` desc) |
| `tm` | период (`-1`, `1`, `3`, `7`, `14`, `32`) |
| `start` | смещение страницы (50 записей) |

Разбор: `#tor-tbl tbody tr`; заголовок — `a[data-topic_id]` (fallback:
`td.t-title a[href*="viewtopic.php"]`); категория — `td.f-name a`; автор —
`td.u-name a`; размер — `td.tor-size[data-ts_text]`; сиды — `b.seedmed`;
личи — `td.leechmed`; скачивания — `td.number-format`; дата —
`td[data-ts_text]`; статус — `span.tor-icon`. Фильтр по сидам применяется
после разбора, чтобы не терять пагинацию трекера.

### 5.4 Раздача

`GET /forum/viewtopic.php?t={id}&start={page*?}`. Посты —
`tbody[id^="post_"]`, первый пост считается описанием. Из него извлекаются:
заголовок, автор, дата, размер, сиды/личи/скачивания, постер, изображения,
MediaInfo, hash/magnet и HTML описания.

Санитизация:
- `ammonia` удаляет скрипты, обработчики событий и опасные схемы;
- `rewrite_urls` абсолютизирует `href`/`src` относительно форума;
- изображения фильтруются, постер выбирается отдельно;
- ссылки открываются через `open_url`, а не внутри WebView.

Спойлеры RuTracker имеют структуру `.sp-wrap > .sp-head + .sp-body`.
Frontend не показывает `.sp-body`, пока JS не добавит `.is-open`; заголовок
получает `role="button"`, `tabindex="0"` и управляется Enter/Space.

### 5.5 Файлы торрента

`GET /forum/dl.php?t={id}` возвращает bencode. Собственный парсер
(`bencode.rs`) поддерживает словари, списки, байтовые строки и целые числа,
извлекает `info.name`, `info.files[].path/length` и считает общий размер.
Ошибки бенкода маппятся в `torrent_parse`.

### 5.6 Сессия, Firefox и капча

Основной путь входа не отправляет пароль через HTTP-клиент:

1. `browser_login` вызывает `external_browser::launch_login()` и открывает
   `{base_url}/login.php` в обычном окне Firefox (не в приватном: приватные
   cookies не попадают в `cookies.sqlite`).
2. Пока окно открыто, приложение раз в секунду копирует `cookies.sqlite`
   (вместе с `-wal`/`-shm`) из найденных Firefox-профилей во временный каталог
   и читает `moz_cookies`. Копия нужна, потому что работающий Firefox держит
   базу заблокированной.
3. Когда появляется `bb_session`, cookies импортируются в `cookie_store` и
   сразу сохраняются в `cookies.enc`. Проверка сессии выполняется отдельно;
   сетевой сбой не отменяет уже импортированные cookies.
4. `firefox_user_agent()` берёт версию из `firefox --version`; `cf_clearance`
   привязан к User-Agent и IP, поэтому клиент обязан представляться так же,
   как браузер.
5. После успешной проверки username сохраняется в keyring; повторный запуск
   поднимает сессию из `cookies.enc`.

`import_firefox_session` делает то же самое без открытия окна — для случая,
когда пользователь уже вошёл в Firefox. `cancel_browser_login` снимает флаг
ожидания; polling завершается по таймауту 10 минут.

Запасной путь `login`:

1. `GET login.php` — ищет `bb_session` и разбирает форму.
2. Если в форме есть капча, `PendingLogin` сохраняет action/hidden-поля и
   возвращает `captchaRequired` с data-URL картинки.
3. Повторный `login` с `captcha` отправляет форму в cp1251.
4. Успех определяется по cookie `bb_session`.

Cookie jar шифруется AES-256-GCM и пишется в `cookies.enc` при импорте,
сохранении настроек и завершении приложения. Используется
`save_incl_expired_and_nonpersistent`, иначе session-cookies RuTracker
(`expiry=0`) терялись бы при сериализации.

## 6. Тема и MD3

### 6.1 Источники

`ThemeSettings.source` (`auto`, `noctalia`, `matugen`, `gtk`, `pywal`)
выбирает предпочтительный backend. Выбранный источник пробуется первым; если
его файлов нет, загрузчик откатывается к автоопределению. Поле
`ThemeSettings.custom_file` учитывается только в режиме `auto`.

`ThemeLoader::find_palette` в режиме `auto` перебирает:

1. custom-файл из `ThemeSettings.custom_file`
   (Noctalia Lua, JSON/QML/CSS/pywal/Matugen);
2. Noctalia `config.toml` → `custom` → `community` → `builtin`;
3. `~/.config/hypr/noctalia.lua` — палитра, экспортированная Noctalia для
   Hyprland; разбираются `local role = "rgb(...)"` и таблица `colors`;
4. Noctalia cache/state (`json`, `qml`);
5. Matugen JSON (`~/.config/matugen`, `~/.cache/matugen`);
6. GTK 4/3 CSS (`@define-color`, `@media` blocks), включая Matugen CSS;
7. pywal `colors.json`;
8. встроенный baseline (светлый/тёмный).

Режим `noctalia` перебирает только шаги 2–4, `matugen` — Matugen JSON и GTK CSS
с меткой Matugen, `gtk` и `pywal` — соответствующие файлы. Если выбранный
backend пуст, используется обычная цепочка. Частичная палитра дополняется
ролями из GTK или baseline. `ThemeSnapshot` содержит `tokens`, `mode`,
`source`, `source_kind`, `fallback`, `availableSources`, `updatedAt`,
`pureBlack`.

### 6.2 Токены

`palette.rs` нормализует имена (`surface_container_high`, `surfaceContainerHigh`,
`surface-container-high` → один ключ). `tokens.rs` строит полный набор MD3-ролей:
primary/secondary/tertiary + on/container, surface + все контейнеры, outline,
error, inverse, scrim, seed, success, warning, hover. Недостающие роли
выводятся смешением цветов; контраст on-surface корректируется до читаемого.

Frontend получает camelCase-токены и записывает их в CSS-переменные
`--md-*`. Начальный CSS содержит тёмный fallback, поэтому первый кадр не белый.

### 6.3 Watcher

`watch_targets` собирает существующие файлы и каталоги Noctalia (включая
`~/.config/hypr/noctalia.lua`), Matugen, GTK, pywal и custom-файла. `notify`
слушает их рекурсивно; при изменении вызывается `ThemeLoader::load()`, snapshot
сохраняется в `AppState` и отправляется событием `theme-changed`. Watcher
пересоздаётся при сохранении настроек.

## 7. Frontend

`ui/app.js` — один IIFE без зависимостей. Основные блоки:

- `state` — конфиг, тема, сессия, результаты, текущая раздача, история;
- `invoke()` — обёртка над Tauri IPC с нормализацией ошибок;
- `applyTheme()` — CSS-переменные + `color-scheme`;
- `renderResults()`, `renderTopic()`, `renderFiles()`, `renderComments()`;
- `renderSettings()` — карточки аккаунта, темы, прокси, загрузок, клиента;
- `openLoginDialog()` — Firefox-вход, импорт сессии, капча, показ пароля;
- `browserLogin()` / `importFirefoxSession()` — вызов Tauri-команд и обработка
  события `browser-login`;
- download history в `localStorage` (`rutracker-desktop.downloads.v1`).

Навигация — три вида в NavigationRail: поиск, загрузки, настройки. Раздача
открывается внутри `view-topic` с вкладками «Описание / Файлы / Комментарии».
Состояние фильтров сохраняется в форме и синхронизируется с конфигом.

Скачивание `.torrent` не передаёт файл системе: `downloadTorrent()` вызывает
`download_torrent`, Rust пишет байты в папку загрузок, а UI добавляет запись в
историю. Кнопка «Показать в папке» открывает каталог, а не файл, поэтому
браузер не запускается.

Доступность: видимый focus-ring, `aria-*` у переключателей и вкладок,
`aria-live` у результатов, закрытие диалогов по Esc, управление спойлерами с
клавиатуры.

## 8. Безопасность

- Пароли: keyring → AES-256-GCM fallback (`secrets.enc`).
- Cookies: AES-256-GCM (`cookies.enc`).
- Ключ fallback: `~/.local-key`, режим `0600`; каталоги `0700`.
- Атомарная запись: временный файл → `fsync` → `rename`.
- HTML: `ammonia` + абсолютизация ссылок; внешние переходы только через
  `xdg-open`.
- Имена файлов: `safe_filename()` удаляет `/`, `\`, управляющие символы и
  ограничивает длину.
- URL: `open_url` разрешает только `http`/`https`, `open_magnet` — только
  `magnet:`.
- TLS-проверка не отключается.

Ограничение fallback-режима: ключ лежит рядом с шифротекстом, поэтому защищает
от случайного доступа, но не от вредоносного процесса под тем же пользователем.
Это осознанный компромисс для систем без Secret Service.

## 9. Тесты и проверки

```
cargo test --workspace          # unit + integration
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
node --check ui/app.js
scripts/check.sh                # всё перечисленное
```

Покрыто:

- `rutracker-client/tests/parsers.rs` — поиск, топик, логин, категории,
  cp1251-фикстуры, фильтр сидов, санитизация, пагинация;
- `bencode.rs` — разбор словарей/списков/строк, ошибки;
- `rutracker-theme` — парсеры Noctalia/Matugen/GTK/pywal, Noctalia Lua,
  нормализация ролей, контраст, fallback (30 тестов);
- `rutracker-core` — конфиг, HTTP/HTTPS-прокси, пути, шифрование;
- `commands.rs` — безопасные имена файлов.

Всего 61 unit- и integration-тестов (9 client unit + 5 parser fixtures +
12 core + 5 desktop + 30 theme). В debug-сборке дополнительно проверялись
реальные сценарии: импорт Firefox-сессии, поиск через HTTPS-прокси и
скачивание `.torrent` без запуска браузера.

Frontend проверялся headless-браузером на mock-IPC: поиск, карточка, файлы,
комментарии, настройки, загрузки, логин, спойлеры, lightbox. Скриншоты в
`docs/screenshots/` сделаны из этого же UI с демонстрационными данными.

## 10. Упаковка

`packaging/PKGBUILD`:

- `depends`: `webkit2gtk-4.1`, `gtk3`, `xdg-utils`, `hicolor-icon-theme`;
- `makedepends`: `rust`, `cargo`, `pkgconf`;
- `build()`: `cargo build --release --locked -p rutracker-desktop`;
- `package()`: бинарник, `.desktop`, AppStream, лицензия, SVG и PNG 16–512.

`scripts/package-arch.sh` собирает исходный tar.gz из рабочего дерева (без
`target`, `.git`, артефактов пакета), затем запускает `makepkg --force
--cleanbuild`; с `--install` добавляет `--install --noconfirm`.

Репозиторий проекта: `https://github.com/harryspro777/rutracker-desktop`. Для AUR осталось переключить `source` на release-архив и указать checksums.

## 11. Известные ограничения и направления развития

1. **Реальная сеть.** Прямой доступ к `rutracker.org` из некоторых сетей
   блокируется Cloudflare; проверенный путь — HTTPS-прокси официального
   плагина. Парсеры дополнительно покрыты cp1251-фикстурами.
2. **Firefox-вход.** Профили ищутся по стандартным путям; Flatpak/Snap или
   нестандартный `MOZ_*` могут потребовать ручного пути. Сессия привязана к
   IP и User-Agent, поэтому после смены прокси может понадобиться повторный вход.
3. **Расширение.** XPI нельзя выполнить внутри WebView; поддержана только его
   сетевая часть (TLS-прокси и адрес трекера).
4. **Капча.** Базовая поддержка в запасном входе по паролю.
5. **Категории.** При недоступности `index.php` используется статический
   fallback-список.
6. **Torrent-клиенты.** Нет управления существующими раздачами, выбора
   категории/пути в qBittorrent, magnet-отправки в Transmission.
7. **История.** Только локальный `localStorage`; можно перенести в SQLite в
   `~/.local/share`.
8. **Упаковка.** Иконки и AppStream готовы, но URL и checksums — плейсхолдеры.
9. **Локализация.** Интерфейс русский; строки можно вынести в i18n-словарь.

## 12. Полезные команды

```bash
# лог темы и источник палитры
RUST_LOG=rutracker_theme=debug cargo run -p rutracker-theme --example dump

# отладочный парсер на локальном HTML
cargo run -p rutracker-client --example debug_parse -- path/to/page.html

# smoke-тесты debug-сборки (release их не содержит)
RUTRACKER_IMPORT_SESSION=1 ./target/debug/rutracker-desktop
RUTRACKER_SMOKE_SEARCH='матрица' ./target/debug/rutracker-desktop
RUTRACKER_SMOKE_DOWNLOAD=6943806 ./target/debug/rutracker-desktop

# проверка пакета без установки
scripts/package-arch.sh

# установка пакета
scripts/package-arch.sh --install
```
