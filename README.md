<div align="center">

<img src="internal/web/assets/icon.svg" alt="SRV Blade Conduit S" width="72" height="72" />

# SRV

**Native GPU Desktop, Web/Mobile & Terminal Multiplexer for Remote AI Agents and SSH Servers**

[![Go](https://img.shields.io/badge/Go-1.24+-00ADD8?style=flat-square&logo=go&logoColor=white)](cmd/srv/main.go)
[![Rust GPUI](https://img.shields.io/badge/Desktop-Rust%20GPUI-0078D4?style=flat-square&logo=rust&logoColor=white)](desktop/)
[![License](https://img.shields.io/badge/Platform-Linux%20%7C%20macOS%20%7C%20Windows-555555?style=flat-square)](#установка)

</div>

`srv` объединяет в одном инструменте **нативный десктоп-клиент на Rust + GPUI** (в стиле VS Code Dark Modern, ~50–70 МБ RAM, без Electron/WebView), **веб/мобильный пульт** и **TUI-мультиплексор в терминале**. Все клиенты подключаются к одним и тем же живым PTY-сессиям (Claude Code, Agy, OpenCode, JCode, Codex, Gemini, Shell) на ваших серверах.

---

## Возможности

- **Нативный десктоп `srv-desktop` (`desktop/`, Rust + GPUI + `alacritty_terminal`)**:
  - Один нативный процесс с GPU-рендерингом (Vulkan / Metal / DirectX), без браузерного движка.
  - Интерфейс 1:1 VS Code Dark Modern: Titlebar с Command Center (`Ctrl+K`), Activity Bar, Explorer (`SERVERS` / `SESSIONS` / `FILES` сразу при запуске), вкладки, сплит (`Ctrl+D`), панель промптов (`Ctrl+Shift+P`), Status Bar с удалённым индикатором, живыми передачами файлов и телеметрией сервера.
  - **Настройки (`Ctrl+,` или ⚙️ в Activity Bar)** с сохранением в `~/.config/srv/desktop.json`: раздельный контроль масштаба UI (`75%–135%`), размера и гарнитуры шрифта для терминала (`SF Mono`, `JetBrains Mono`, `Fira Code`, `Monocraft`), редактора кода и UI, параметров движка передачи файлов и автообновлений.
  - **Нулевая задержка ввода на высоком пинге**: прямой бинарный WebSocket (`TCP_NODELAY`), пер-строчный кеш шейпинга шрифтов и Mosh-style **Predictive Local Echo** (0 мс отклик даже при RTT 600+ мс).
  - **Живые вкладки редактора кода (`EditorPane`)**: клик по файлу в Explorer (`FILES`) или Remote Files (`Ctrl+B`) открывает его во вкладке или рядом с терминалом агента; WebSocket `/api/files/watch` показывает правки агента в реальном времени (зелёный/синий/красный diff-gutter + автопрокрутка `Follow Edits`), подсветка синтаксиса, `Ctrl+F` поиск и атомарное сохранение `Ctrl+S`.
  - **Низкоуровневый Rust-движок многопоточной передачи файлов (`desktop/src/transfer/`)**: Drag & Drop файлов с ПК прямо в любую папку Explorer или в терминал + скачивание по кнопке; разбиение на чанки (1/2/4 МБ) с work-stealing очередью across `4–16` параллельных потоков, прямой позиционной записью `pwrite`/`pread` (0 лишних копий, <16 МБ RAM), докачкой (`.srvpart.meta`) и SHA-256 проверкой. Два транспорта: **Direct QUIC/UDP P2P** (`quinn` → UDP `60000–61000` мимо reverse proxy с pinned SHA-256 TLS и одноразовым тикетом) и автоматический фолбэк за `<1.2 с` на **Multi-TCP Parallel HTTP/1.1**.
  - **Автообновления**: фоновая проверка новых релизов на GitHub Releases / зеркале по SHA-256, атомарная подмена бинарника и кнопка `Update ready — Restart` в Status Bar (настраивается в `Ctrl+,`).
  - Мгновенная вставка скриншотов из буфера обмена (`Ctrl+V`) и горячий зум шрифта `Ctrl+=` / `Ctrl+-` / `Ctrl+0` (и `Ctrl+Shift+=/-` для UI Scale).
- **Единые имена сессий и синхронизация**: переименование (`Alt+R` или через CLI/Web) синхронизируется между десктопом, вебом, TUI и SSH.
- **Умное подключение серверов (`srv add-server`)**: автоматический SSH-probe (OS/Arch, порты, Caddy), установка бинарника и выбор режима (`node` HTTPS / `ssh` / `docker`).
- **Локальная мульти-серверная панель (`srv panel` / `srv access --web`)**: единый локальный loopback-интерфейс для всех серверов и управления доступом сотрудников (воркеры, квоты CPU/RAM, разрешённые каталоги, QR-инвайты).
- **Мобильный и веб-пульт (`srv web`)**: встроенный UI (Graphite Precision) с xterm.js, потоковым чтением, трекпадом, файловым менеджером (`/api/files/*`) и телеметрией хоста (`/api/system/stats`).
- **Терминальный мультиплексор (`srv`)**: локальные и SSH-панели с вкладками, сплитами, OSC 52 буфером обмена, `dtach`-персистентностью и автоподстройкой тем.

---

## Быстрая установка

### Linux / macOS

```sh
# Только CLI + TUI
curl -fsSL https://get.95.133.236.222.sslip.io/install.sh | sh

# CLI + нативный десктоп srv-desktop
curl -fsSL https://get.95.133.236.222.sslip.io/install.sh | sh -s -- --desktop
```

Устанавливает бинарник в `~/.local/bin/srv` (и `~/.local/bin/srv-desktop` при `--desktop`), проверяет SHA-256 и при первом запуске открывает мастер настройки.

### Windows (PowerShell x64)

```powershell
# CLI + TUI
irm https://get.95.133.236.222.sslip.io/install.ps1 | iex

# CLI + нативный десктоп
& ([scriptblock]::Create((irm https://get.95.133.236.222.sslip.io/install.ps1))) -Desktop
```

---

## Сборка из исходников

### Go CLI / Сервер (`srv`)

```sh
./build.sh
# или кросс-сборка всех платформ в dist/ с SHA256SUMS:
./scripts/build-release.sh
```

### Нативный десктоп (`srv-desktop`)

Требуется Rust 1.85+ (на Linux дополнительно `libxkbcommon-dev`, `libxkbcommon-x11-dev`, `libvulkan-dev` / `mesa-vulkan-drivers`).

```sh
cd desktop
cargo build --release
install -m 0755 target/release/srv-desktop ~/.local/bin/srv-desktop
```

---

## Основные команды

| Команда | Назначение |
|---|---|
| `srv` | Открыть терминальный мастер и рабочее пространство |
| `srv-desktop` | Запустить нативное GPUI-приложение |
| `srv init` | Первичная настройка `~/.config/srv/config.yaml` и `~/.ssh/srv-hosts.conf` |
| `srv add-server user@host` | Автоматически подключить новый сервер (probe → install → config) |
| `srv panel` | Запустить локальную мульти-серверную веб-панель (`127.0.0.1`) |
| `srv access --web` | Открыть управление доступом и воркерами в браузере |
| `srv deploy-web srv1 --apply-caddy` | Развернуть `srv web` на удалённом сервере с Caddy HTTPS |
| `srv doctor` | Проверить PTY, SSH ControlMaster, буфер обмена и доступность узлов |
| `srv setup wezterm \| ghostty \| alacritty` | Настроить горячие клавиши терминала (`Shift+Enter`, `Ctrl+Enter`) |

### Управление сессиями из CLI / SSH

```sh
srv web new --agent claude --dir '~/projects/app' --attach
srv web ls
srv web attach ID
ssh -T srv1 'srv session list --json'
ssh -T srv1 'srv session create --dir ~/project --agent claude --name "API" --json'
ssh -T srv1 'srv session kill ID'
```

---

## Горячие клавиши `srv-desktop`

| Клавиши | Действие |
|---|---|
| `Ctrl+K` / `F1` | Command Center (поиск серверов, сессий и команд) |
| `Ctrl+N` | Новая сессия агента или shell |
| `Ctrl+D` | Сплит-режим (терминал + терминал или код + терминал агента) |
| `Ctrl+B` | Открыть / скрыть Remote Files (клик по файлу → вкладка редактора, иконка сплита → открыть сбоку) |
| `Ctrl+\` | Скрыть / показать левый Explorer |
| `Ctrl+Shift+P` | Нижняя панель многострочного Prompt Composer |
| `Ctrl+V` | Вставка текста или мгновенная загрузка скриншота из буфера в сессию |
| `Alt+R` | Переименовать активную сессию |
| `Ctrl+S` / `Ctrl+Shift+S` | Сохранить открытый файл на сервер (с проверкой конфликта / принудительно) |
| `Ctrl+F` | Поиск внутри открытого файла |
| `Ctrl+,` | Открыть / закрыть панель настроек (UI Scale, шрифты, потоки передачи, автообновления) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Изменить или сбросить размер шрифта активного терминала/редактора (`7.0px .. 20.0px`) |
| `Ctrl+Shift+=` / `Ctrl+Shift+-` | Увеличить / уменьшить масштаб UI (`75% .. 135%`) |

---

## Архитектура проекта

```text
cmd/srv/               Точка входа CLI, TUI, panel, web, onboard
internal/
  config/              Конфиг ~/.config/srv/config.yaml (общий с desktop)
  workspace/           Встроенный VT/PTY-мультиплексор (вкладки, сплиты, OSC 52)
  ui/                  TUI-мастер проектов, сессий и управления доступом
  web/                 HTTPS/WS сервер, PTY-хаб, /api/files/{preview,watch,write,upload-*,p2p-ticket}, QUIC/UDP P2P data-plane
  web/assets/          Встроенный мобильный/веб UI (Graphite Precision, xterm.js)
  onboard/             SSH-probe и автоматический деплой srv add-server
  panel/               Локальная loopback control-plane панель
  nodeclient/          Клиент HTTPS-узлов и join/access CLI
desktop/               Нативное десктоп-приложение на Rust + GPUI + alacritty_terminal
  src/terminal/        Эмулятор, Predictive Local Echo, кеш шейпинга строк, буфер обмена
  src/transfer/        Multi-TCP parallel + Direct QUIC/UDP P2P (quinn) + positional pwrite/resume + SHA-256
  src/updater.rs       Фоновое автообновление с SHA-256 верификацией и атомарной заменой бинарника
  src/views/           VS Code Dark Modern workbench, TerminalPane, live EditorPane, Settings, Access, Onboard
deploy/                Systemd-юниты и скрипты деплоя зон доступа
```

---

## Тестирование и проверка

```sh
# Go-тесты и статический анализ
go test ./...
go test -race ./internal/web ./internal/panel ./internal/onboard ./internal/config ./internal/ui
go vet ./...

# Rust GPUI-тесты (Predictive Echo, line diff, row hash, config, SVG icons)
cd desktop && cargo test

# X11-интеграционные тесты мультиплексора
xvfb-run -a tests/workspace-x11.sh alacritty
xvfb-run -a tests/overlay-x11.sh alacritty
```

Подробная спецификация визуальной системы находится в [DESIGN.md](DESIGN.md).
