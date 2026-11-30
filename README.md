<div align="center">

<img src="desktop/assets/srv-desktop.svg" alt="SRV" width="80" height="80" />

# SRV

**Нативное GPU-приложение, веб-пульт и TUI-мультиплексор для удалённых AI-агентов и SSH-серверов**

[![Release](https://img.shields.io/github/v/release/MiracleWeb3/srv?style=flat-square&color=0078D4&label=Release)](https://github.com/MiracleWeb3/srv/releases/latest)
[![Rust GPUI](https://img.shields.io/badge/Desktop-Rust%20%2B%20GPUI-0078D4?style=flat-square&logo=rust&logoColor=white)](desktop/)
[![Go](https://img.shields.io/badge/Server%20%26%20CLI-Go%201.24+-00ADD8?style=flat-square&logo=go&logoColor=white)](cmd/srv/main.go)
[![Platforms](https://img.shields.io/badge/OS-Windows%20%7C%20Linux%20%7C%20macOS-333333?style=flat-square)](#установка-за-12-клика)

</div>

`SRV` — это единое рабочее пространство в стиле **VS Code** для работы с удалёнными серверами и живыми PTY-сессиями AI-агентов (**Claude Code**, **Agy**, **OpenCode**, **JCode**, **Codex**, **Gemini**, **Shell**).

Внутри — **нативный клиент `srv-desktop` на Rust + GPUI** (~60–80 МБ RAM, GPU-рендеринг через Vulkan / DirectX / Metal, без Electron и WebView), **веб/мобильный пульт** и **консольный TUI-мультиплексор `srv`**.

---

## Установка за 1–2 клика

Каждый установщик сразу ставит **оба компонента** — нативный `SRV Desktop` (с иконками на рабочем столе, в меню и панели) и консольный `srv` CLI.

| Платформа | Установщик (1–2 клика) | Как установить |
|---|---|---|
| **Windows (x64)** | [**Скачать `SRV-Desktop-Setup-x64.exe`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-Setup-x64.exe) | Запустите `.exe` → «Далее» → готово (без прав администратора, создаёт ярлыки на рабочем столе и в «Пуск», добавляет `srv` в `PATH`). |
| **Linux (Ubuntu / Debian / Mint)** | [**Скачать `SRV-Desktop-linux-amd64.deb`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-linux-amd64.deb) | Двойной клик по `.deb` или `sudo apt install ./SRV-Desktop-linux-amd64.deb`. |
| **macOS (Apple Silicon)** | [**Скачать `SRV-Desktop-macos-arm64.dmg`**](https://github.com/MiracleWeb3/srv/releases/latest/download/SRV-Desktop-macos-arm64.dmg) | Откройте `.dmg` и перетащите **SRV.app** в `Applications`. |
| **Все файлы релиза** | [**GitHub Releases**](https://github.com/MiracleWeb3/srv/releases/latest) | Портативные бинарники + контрольные суммы `SHA-256`. |

### Установка одной командой в терминале

**Linux / macOS:**
```sh
curl -fsSL https://github.com/MiracleWeb3/srv/releases/latest/download/install.sh | sh
```
Ставит `srv` и `srv-desktop` в `~/.local/bin`, проверяет `SHA-256`, устанавливает иконку и ярлыки в меню приложений и на рабочий стол (`~/Desktop`). Для серверов без GUI добавьте `--cli-only`.

**Windows (PowerShell):**
```powershell
irm https://github.com/MiracleWeb3/srv/releases/latest/download/install.ps1 | iex
```
Ставит `srv.exe` и `srv-desktop.exe` в `%LOCALAPPDATA%\SRV`, проверяет `SHA-256`, добавляет в `PATH` и создаёт ярлыки с иконкой на Рабочем столе и в «Пуск».

---

## Интерфейс

<p align="center">
  <img src="docs/images/srv-workspace.png" alt="SRV Desktop — Code & Agent Split Workspace" width="100%" />
</p>

<p align="center">
  <img src="docs/images/srv-theme-deus-ex.png" alt="SRV Desktop — Built-in Game & Studio Themes" width="49%" />
  <img src="docs/images/srv-theme-katana-zero.png" alt="SRV Desktop — Katana ZERO Theme" width="49%" />
</p>

---

## Возможности

- **Нативный Rust + GPUI движок**: один лёгкий процесс с аппаратным рендерингом (Vulkan / DirectX / Metal), ~1% CPU в простое, мгновенный запуск и нативные иконки окна/панели на Windows, Linux (X11 `_NET_WM_ICON` + `WM_CLASS` + `.desktop`) и macOS.
- **Полностью перетаскиваемый VS Code-интерфейс**:
  - Вкладки кода и сессий агентов свободно перетаскиваются мышью (внутри группы, между левой и правой панелью, или к правому краю окна для авто-сплита).
  - Перетаскивайте пустую область полосы вкладок, чтобы поменять местами левый и правый блоки, перетаскивайте **EXPLORER** влево/вправо, меняйте порядок секций `SERVERS` / `SESSIONS` / `FILES`, плавно тяните разделители ширины и высоты. Раскладка сохраняется автоматически.
- **Вложенное дерево файлов VS Code в Explorer**:
  - Ленивая подгрузка каталогов, иконки типов файлов, быстрое открытие в редакторе, скачивание, копирование пути, удаление и Drag & Drop файлов с ПК прямо в любую папку сервера.
- **Живой редактор кода (`EditorPane`)**:
  - WebSocket `/api/files/watch` показывает правки AI-агента в реальном времени (зелёный/синий/красный diff-gutter + режим `Follow Edits`), подсветка синтаксиса, `Ctrl+F` поиск, атомарное сохранение `Ctrl+S` и плавный горизонтальный скролл (`Shift + колесо`, трекпад, нижний скроллбар, фиксированная колонка номеров строк).
- **Нулевая задержка ввода на высоком пинге**:
  - Бинарный WebSocket (`TCP_NODELAY`), автопереподключение, пер-строчный кеш шейпинга шрифтов и Mosh-style **Predictive Local Echo** (0 мс отклик даже при RTT 400–600+ мс).
- **6 встроенных тем + глобальный UI Scale (`75%–135%`)**:
  - `Dark Modern`, `Deus Ex: HR`, `Fallout: New Vegas`, `Katana ZERO`, `Half-Life: Black Mesa`, `Warm Obsidian` — переключение мгновенно без перезапуска (`Ctrl+,`). Раздельные шрифты и размеры для UI, терминала и редактора кода.
- **Многопоточный Rust-движок передачи файлов (`desktop/src/transfer/`)**:
  - Чанки `1–8 МБ`, work-stealing across `4–16` потоков, позиционная запись `pwrite`/`seek_write` без лишних копий (<16 МБ RAM), докачка `.srvpart` и проверка `SHA-256`.
  - **Direct QUIC/UDP P2P** (`quinn`, UDP `60000–61000` мимо reverse proxy) с автоматическим фолбэком за `<1.2 с` на **Multi-TCP Parallel HTTP/1.1**.
- **Автообновления**: фоновая проверка GitHub Releases по `SHA-256` и атомарная замена бинарника для `srv-desktop` и `srv` (`srv update`).
- **Подключение серверов за 1 команду (`srv add-server`)**: SSH-probe, установка `srv`, настройка Caddy HTTPS и синхронизация конфигов между Linux, Windows (`%APPDATA%\srv\config.yaml`) и macOS.
- **Управление доступом команды (`srv access`)**: воркеры, квоты CPU/RAM, разрешённые каталоги, QR-инвайты и мгновенный отзыв токенов.

---

## Горячие клавиши `srv-desktop`

| Клавиши | Действие |
|---|---|
| `Ctrl+K` / `F1` | Command Center (поиск серверов, сессий и команд) |
| `Ctrl+N` | Новая сессия AI-агента или shell |
| `Ctrl+B` | Скрыть / показать Explorer (`SERVERS`, `SESSIONS`, `FILES`) |
| `Ctrl+\` / `Ctrl+D` | Открыть / закрыть сплит-режим (код рядом с агентом) |
| `Ctrl+Shift+P` | Нижняя панель многострочного Prompt Composer |
| `Ctrl+V` | Вставка текста или мгновенная загрузка скриншота из буфера в агента |
| `Alt+R` | Переименовать активную сессию (синхронизируется везде) |
| `Ctrl+S` / `Ctrl+Shift+S` | Сохранить открытый файл на сервер |
| `Ctrl+F` | Поиск внутри открытого файла |
| `Shift + колесо` | Горизонтальная прокрутка в редакторе кода |
| `Ctrl+,` | Настройки (темы, UI Scale, шрифты, потоки передачи, автообновления) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Размер шрифта активного терминала / редактора |
| `Ctrl+Shift+=` / `Ctrl+Shift+-` | Масштаб всего интерфейса (`75%–135%`) |

---

## Основные команды CLI

| Команда | Назначение |
|---|---|
| `srv-desktop` | Запустить нативное GPUI-приложение |
| `srv` | Открыть консольный TUI-мультиплексор |
| `srv add-server user@host` | Подключить новый удалённый сервер (probe → install → config) |
| `srv init` | Первичная настройка конфига и SSH-алиасов |
| `srv panel` | Запустить локальную мульти-серверную веб-панель (`127.0.0.1`) |
| `srv access --web` | Управление воркерами, квотами и инвайтами |
| `srv deploy-web srv1 --apply-caddy` | Развернуть `srv web` с Caddy HTTPS на удалённом сервере |
| `srv update` | Обновить `srv` до последнего релиза по `SHA-256` |
| `srv doctor` | Диагностика SSH, PTY, буфера обмена и узлов |

---

## Сборка из исходников

### Нативный клиент (`srv-desktop`)

Требуется Rust 1.85+. На Linux дополнительно: `libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libvulkan-dev`.

```sh
cd desktop
cargo test
cargo build --release
```

### Go CLI и сервер (`srv`)

```sh
./build.sh
# или кросс-сборка всех платформ в dist/ с SHA256SUMS:
./scripts/build-release.sh
```

---

## Архитектура

```text
cmd/srv/               Точка входа CLI, TUI, panel, web, onboard, update
internal/
  config/              Общий конфиг (~/.config/srv/config.yaml | %APPDATA%\srv\config.yaml)
  workspace/           Встроенный VT/PTY-мультиплексор (вкладки, сплиты, OSC 52)
  web/                 HTTPS/WS сервер, PTY-хаб, /api/files/*, QUIC/UDP P2P data-plane
  onboard/             SSH-probe и автоустановка srv add-server
  updater/             Автообновление CLI/сервера с проверкой SHA-256
desktop/               Нативное десктоп-приложение на Rust + GPUI + alacritty_terminal
  assets/              Иконки (.svg, .png, .ico, .rc, .desktop)
  src/terminal/        Эмулятор, Predictive Local Echo, кеш шейпинга строк, буфер обмена
  src/transfer/        Multi-TCP parallel + Direct QUIC/UDP P2P (quinn) + positional pwrite/resume
  src/views/           VS Code workbench, TerminalPane, live EditorPane, Settings, Access, Onboard
  src/window_icon.rs   X11 _NET_WM_ICON и нативная интеграция окна
packaging/             Сборщики 1-click пакетов: Windows (Inno Setup), Linux (.deb), macOS (.dmg)
```

---

## Тестирование

```sh
go test -race ./internal/web ./internal/config ./internal/updater
go vet ./...
cd desktop && cargo test
```
