<div align="center">
  <img src="ui/src/assets/vera-face.svg" width="72" height="72" alt="Vera logo">
  <h1>Vera</h1>
  <p><a href="#english">English</a> · <a href="#русский">Русский</a></p>
  <p>
    <img alt="Windows x64" src="https://img.shields.io/badge/Windows-x64-0078D4?style=flat&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZiIgZD0iTTEgMy41IDEwIDJ2OUgxem0xMS0xLjhMMjMgMHYxMUgxMnpNMSAxM2g5djlsLTktMS41em0xMSAwaDExdjExbC0xMS0xLjd6Ii8%2BPC9zdmc%2B">
    <img alt="Rust stable" src="https://img.shields.io/badge/Rust-stable-CE422B?style=flat&amp;logo=rust&amp;logoColor=white">
    <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8D8?style=flat&amp;logo=tauri&amp;logoColor=white">
    <img alt="React 18" src="https://img.shields.io/badge/React-18-149ECA?style=flat&amp;logo=react&amp;logoColor=white">
    <img alt="TypeScript 5" src="https://img.shields.io/badge/TypeScript-5-3178C6?style=flat&amp;logo=typescript&amp;logoColor=white">
    <img alt="Node.js 24" src="https://img.shields.io/badge/Node.js-24-339933?style=flat&amp;logo=nodedotjs&amp;logoColor=white">
  </p>
  <sub>English &amp; Russian &nbsp;·&nbsp; 1.1.3 (source / исходники)</sub>
</div>

## English

**English** · [Русский](#русский)

**A voice and text assistant for Windows that runs on your PC.**

Ask Vera to make a file, remember something for later, or set a timer without leaving the app you’re in.

[Run Vera](#run-vera) · [User guide](https://docs.agentvera.ru/en.html) · [Workspace recipes](docs/workflows.md#english) · [Website](https://agentvera.ru/en/) · [Published release](https://github.com/tripleguard/Vera/releases/latest)

> This page describes the Rust app on `main`. The [v1.1.2 installer](https://github.com/tripleguard/Vera/releases/tag/v1.1.2) predates the Rust migration. To try the workspace, animations and language switch shown here, [run from source](#run-vera).

### Meet Mini Vera

Vera’s chibi character lives in a small floating window. Click her to open or hide the chat, drag her to move her, or right-click for a short run and jump. She turns her head towards the pointer, waves hello, listens while you speak and puts on glasses to work at her laptop. Leave her idle with autonomous activities enabled and she’ll yawn and fall asleep.

| Music | Shy | Puzzled |
| :---: | :---: | :---: |
| <img src="ui/src/assets/vera-mini-music.webp" width="108" height="144" alt="Vera dances in headphones with her eyes closed and notes above her"> | <img src="docs/images/mini-vera-shy-loop.webp" width="108" height="144" alt="Vera blushes and covers her face with her hands"> | <img src="docs/images/mini-vera-puzzled-loop.webp" width="108" height="144" alt="Vera tilts her head and shrugs"> |

| Sleep | Jump | Greeting |
| :---: | :---: | :---: |
| <img src="docs/images/mini-vera-sleep-loop.webp" width="108" height="144" alt="Vera sleeps on a pillow with floating Zzz"> | <img src="docs/images/mini-vera-jump-loop.webp" width="108" height="144" alt="Vera jumps into the air and lands"> | <img src="docs/images/mini-vera-greet-loop.webp" width="108" height="144" alt="Vera smiles and waves hello with one hand"> |

| Searching | Sitting on the taskbar |
| :---: | :---: |
| <img src="ui/src/assets/vera-mini-search.webp" width="108" height="144" alt="Vera uses a magnifying glass"> | <img src="ui/src/assets/vera-mini-seated-legs.webp" width="108" height="144" alt="Vera sits and swings her legs"> |

<sub>These previews repeat so you can see the full animations. In the app, greetings, jumps and reactions play when triggered; seated gestures occur only occasionally.</sub>

Say **“Vera, you’re the best!”** and she can blush. When she has to ask what you meant, she can shrug. Vera takes out her magnifying glass while searching your files or folders by name, searching the web or reading a web page. The headphone dance starts when Windows reports music playing in a supported desktop player, such as **Spotify or Yandex Music**. It doesn’t listen to your audio or read track titles. Telegram voice messages and ordinary browser playback intentionally don’t trigger it, even if a browser tab is playing music.

Prefer to keep her out of the way? In **Settings → General → Mini-Vera**, turn on **Sit on the taskbar**. She starts at the left of the primary bottom taskbar, breathes and blinks, and occasionally waves or swings her legs. Click her head or upper body to open or hide the chat. During supported music playback she puts on headphones and moves her hands without leaving her seat. Drag her by the head along the taskbar or onto another supported monitor; Vera remembers the seat. Clicks through her feet reach the taskbar, and she hides during fullscreen use. You can also switch off idle activities or hide the widget and bring it back from the tray. [How the animations work](docs/mini-vera-art.md)

### What you can do

| In Vera | Try it |
| --- | --- |
| **Chat and voice** | Type, click the microphone for one phrase, or enable wake-by-name. Sherpa-ONNX recognizes speech on-device; Supertonic 3 reads replies with a choice of five stock female voices. Text chat still works without a microphone or voice models. |
| **Chat workspace** | New chats open with a simple welcome screen. Write multiline prompts with Shift+Enter; expand the input for longer messages and collapse it again without losing the draft. Open or hide the left session sidebar and the right workspace independently. |
| **Skills** | Ask “Install this skill” with a public GitHub repository link and review the pinned source before confirming. Use `@name` once, apply a skill to one chat, or set a default for all chats. Packages add instructions, not executable plugins. [Skills guide](docs/skills.md#english) |
| **Rich replies** | Read formatted Markdown tables, scroll wide tables horizontally, copy their Markdown or copy a code block with its indentation intact. Completed snippets in supported languages get local syntax highlighting; plain text remains available for large or unfinished blocks. |
| **Project workspace** | Select a folder and ask **“Make a Snake game in HTML.”** Vera can navigate, write files and preview the page without overwriting an existing `index.html`. Use `../` to go up a folder or pick a drive. Looking for a file? Give its name or extension; local search tolerates small typos and transliteration. The selected folder’s root `AGENTS.md` supplies its rules automatically on ordinary model requests, space permitting; you can turn it off for that folder. It supplies project conventions, not additional permissions. [Project rules and context](docs/session-context.md#english) |
| **Terminal and browser** | Say **“Open terminal”** to open the built-in CMD next to chat without a confirmation dialog. Running a command through the agent’s separate PowerShell still requires approval. Ask Vera to search Google in the built-in browser, follow links, go back, scroll and switch supported in-page sections. Compact browser observations use stable element references while the document remains unchanged. Vera reads verified sources and reports when a page cannot be reached; eligible recoverable tool errors can receive one safe repair, not an endless retry. [Browser guide](docs/browser.md) |
| **Office and notes** | Preview Word documents and switch between Excel sheets in the right panel, without Office. Ask Vera to create a workbook, update a range, or make a presentation with native charts and local pictures. Keep notes, checklists and sketches alongside the chat. [Examples and format limits](docs/workflows.md#english) |
| **Images and vision** | Paste an image or screenshot into the chat, extract text with Windows OCR or analyze visual content using a compatible vision model and its matching projector. |
| **Memory** | Say **“Remember that my name is Alice,”** then ask **“What is my name?”** Chat sessions, archives and searchable history are stored locally in SQLite; longer-lived facts are kept in JSON. Vera can also remember compact project context. Search the memory map or list, pin a fact or remove it. |
| **Windows and the web** | Open apps, switch windows, control music and set timers. Try **“Open Spotify,” “Volume five,”** or **“Brightness 50%.”** Explicit volume/brightness levels and supported app launches work without the model. Bare values 0–10 use a ten-point scale; explicit percentages are literal. Brightness needs a supported Windows display. Ask for the local time/date directly, search the web with source links or schedule a topic digest or research task that delivers a DOCX in its own chat. [App discovery](docs/rust-discovery.md) · [System commands](docs/rust-tools.md#короткие-системные-команды--direct-system-commands) |
| **Timers** | When a timer rings, click **×** on its banner in chat. With wake-by-name on, say **“Vera, stop the timer.”** Either action silences the alarm without cancelling future timers. |
| **App discovery** | A small in-memory index covers Start menu/Desktop shortcuts and Windows App Paths, refreshed by native change notifications or a bounded fallback. Vera launches verified exact local targets, including supported Steam shortcuts, and asks when ambiguous. Generic UWP/AUMID and Epic URI launching are not implemented. |
| **Context inspector** | The session’s context meter survives a restart. Open **Context** for a visual breakdown and token estimates by source, then **Raw context** to inspect and copy available text. After restart, **Preview** reconstructs the current sources, not the original request. [Context inspector](docs/session-context.md#english) |
| **Context and editing** | `/compact` condenses older turns into a saved summary with protected references, recognized user restrictions and exact corrections in source order. Recent complete pairs stay verbatim when they fit; the original chat remains intact. Optional auto-compaction is off by default and marks an adaptive input-budget threshold when enabled; managed local models offer a memory-aware Auto window. Edit an earlier message to rewind the conversation and tracked text edits; **Cancel** restores them before you send a replacement. [Rewind limits](docs/session-rewind.md#english) |
| **Tool timeline** | Expand groups to see the command and its bounded output while working. Public answer segments appear between the groups in execution order; new saved replies retain that order after restart. Detailed tool requests and raw outputs are not stored in chat history. |
| **Long-running tasks** | `/plan` shows saved confirmations even after cancellation or restart. `/continue` can refresh an unfinished read-only plan in the original context; it does not replay commands or writes. If a named multi-file creation has exactly one file remaining, explicitly ask to create the remaining file according to the agreed plan. Vera checks the context and existing files and allows only the missing file, without overwriting. [Limits and examples](docs/session-context.md#returning-to-unfinished-work) |

<div align="center">

<a href="docs/images/chat-en.webp"><img src="docs/images/chat-en.webp" width="820" alt="Vera chat in English with a comparison table and syntax-highlighted Python example"></a>

<sub>Example conversation with rich Markdown in the Daylight scheme</sub>

</div>

<details>
<summary>See the new welcome screen</summary>

<a href="docs/images/welcome-en.webp"><img src="docs/images/welcome-en.webp" width="820" alt="New chat welcome screen in the Obsidian scheme, with Vera's portrait and local model controls"></a>

</details>

### Make Vera yours

Start at **Settings → Appearance → Interface language** to switch between English and Russian. On a fresh profile the labels are **Настройки → Оформление → Язык интерфейса**. The choice applies to the interface, built-in command phrases and voice language; your messages and notes aren’t translated. Offline recognition loads one language model at a time.

Settings open in a compact dialog over the chat, with a searchable navigation rail and an expand button. Choose **Color scheme** for 60 searchable palettes (30 light, 30 dark), or **Appearance → Interface font** for bundled Inter, the Windows system font, Arial, Tahoma, Verdana or Calibri. No online fonts are needed. Separate **Chat, General, Model, Voice and Memory** sections configure message size and density, the widget, context and hardware resources, speech and remembered facts. Scheduled tasks have their own entry in the left sidebar. Ordinary settings save automatically; applying a system prompt or restarting the model remains explicit.

**About** shows the actual application version, release notes, help and project links. Click **Check now** there to check the latest public GitHub release. This is a manual version check, not an automatic download or installation. Model-runtime (llama.cpp) updates remain separate, under **More information**.

**To save memory while typing**, leave **Speak replies** set to **Voice requests only**. In the Balanced profile, speech synthesis starts warming up when you press the microphone or Vera hears her name, then unloads after three idle minutes. Economy loads it on demand and unloads after one idle minute. If you also hide Mini Vera, her window is released after 30 seconds; you can bring her back from the tray. [Measured memory use](docs/idle-memory.md#english)

<details>
<summary>See the color scheme catalog</summary>

<a href="docs/images/settings-en.webp"><img src="docs/images/settings-en.webp" width="820" alt="Compact dialog for color scheme selection, displaying all thirty dark themes with search"></a>

</details>

[Explore the current settings](docs/settings-workspace.md#english)

### Run Vera

For packaged Windows builds, see [Releases](https://github.com/tripleguard/Vera/releases) and read the notes for that tag. To run **the current source**, use Windows x64, Git, Node.js 24, Rust with Cargo (MSVC toolchain), Microsoft C++ Build Tools with the Windows SDK, and the WebView2 Runtime. Git is for source checkout and version control; the Windows app does not require Git Bash or WSL. In PowerShell:

```powershell
git clone https://github.com/tripleguard/Vera.git
cd Vera
npm --prefix ui ci
npm --prefix ui start
```

1. **Connect a model.** Use a local GGUF with llama.cpp, or run Ollama / LM Studio on the same PC. To install or update Vera’s managed llama.cpp, use **Settings → About → More information → Model runtime** and confirm in Vera. The update takes effect on restart; save any terminal work first. To use Ollama or LM Studio, enable **Settings → Model → External LLM server** and enter its local address, e.g. `http://localhost:11434/v1` for Ollama or `http://localhost:1234/v1` for LM Studio. Apply a restart if prompted. Model weights aren’t bundled in the repository.
2. **Add voice if you want it.** A source checkout doesn’t include the native voice libraries or speech models. See [voice setup](docs/rust-voice.md) for Sherpa and Supertonic. For English recognition, `node scripts/fetch_english_asr.cjs` fetches and verifies the English model; it doesn’t install the rest of the voice stack. You can start with text alone.

<details>
<summary>How Vera finds your GGUF</summary>

For a source run, put your GGUF in the repository root. To select a specific file, close Vera, set `model.path` to its absolute path in `%LOCALAPPDATA%\VeraDev\Vera\data\config.json` and reopen it. The installed Rust app uses `%LOCALAPPDATA%\Vera\data\config.json` instead.

With an empty path or `auto`, Vera checks the runtime’s search root (the repository in development; `resources/backend` beside the executable in a packaged build), then its parent and grandparent, without scanning subfolders. In the first directory with matches, she chooses the first eligible `.gguf` in filename order, ignoring names containing `mmproj` or `projector`. For image understanding, a compatible vision model and its matching projector are separate requirements. [Model loading code](ui/src-tauri/src/managed_llama.rs) · [Images and Windows OCR](docs/image-processing.md)

</details>

**What stays local?** With a local model and the voice assets installed, chat, speech recognition and synthesis run on your PC. History and memory stay in your profile. Browsing, web search, weather, exchange rates, manual GitHub release checks and component downloads need network access. The model connection accepts a loopback address, not a hosted cloud provider. Telegram integration is disabled.

### Under the hood

The [Rust core](ui/src-tauri/vera-core/src/) handles conversations with the model and executes tools; [Tauri](ui/src-tauri/src/) connects it to the React/TypeScript interface in the system WebView2. There is no Python backend or cloud-model-provider integration. Windows x64 is the supported desktop target; Linux platform code is groundwork, not a released desktop port. Sherpa-ONNX remains the default offline recognizer for Russian and English, with Supertonic 3 for synthesis. TinyASR is a separate experiment, not part of the standard build. Its worker and model files are not included in this repository. From the repository root, `npm --prefix ui run build` builds the renderer, `npm --prefix ui test` runs Rust tests, and `npm --prefix ui run test:renderer` checks the UI in an isolated WebView2 profile.

[Workspace and chat](docs/rust-chat.md) · [Session context](docs/session-context.md#english) · [Terminal](docs/terminal.md) · [Browser](docs/browser.md) · [Memory](docs/rust-memory.md) · [Settings](docs/settings-workspace.md) · [Windows packaging](docs/rust-distribution.md) · [Illustrated user guide](https://docs.agentvera.ru/en.html)

[MIT license](LICENSE) © TripleGuard. Dependencies and model weights have their own licenses.

---

## Русский

[English](#english) · **Русский**

**Голосовая и текстовая помощница для Windows. Работает на вашем компьютере.**

Попросите Веру создать файл, запомнить важную деталь или поставить таймер, не отвлекаясь от работы.

[Запустить Веру](#запуск) · [Руководство](https://docs.agentvera.ru/) · [Примеры работы](docs/workflows.md#русский) · [Сайт](https://agentvera.ru/) · [Опубликованный релиз](https://github.com/tripleguard/Vera/releases/latest)

> Здесь описана Rust-версия из ветки `main`. [Установщик v1.1.2](https://github.com/tripleguard/Vera/releases/tag/v1.1.2) вышел до перехода на Rust. Чтобы попробовать рабочую панель, анимации и переключение языка из этого README, [запустите Веру из исходников](#запуск).

### Знакомьтесь: мини-Вера

Чиби-Вера живёт в небольшом плавающем окне на рабочем столе. Щёлкните по ней, чтобы открыть или скрыть чат, перетащите на удобное место, а правой кнопкой отправьте на короткую пробежку с прыжком. Вера поворачивает голову к курсору, машет рукой, слушает вас, а за работой надевает очки и достаёт ноутбук. Если включены самостоятельные занятия, после долгого бездействия она зевает и засыпает.

| Слушает музыку | Смущается | Недоумевает |
| :---: | :---: | :---: |
| <img src="ui/src/assets/vera-mini-music.webp" width="108" height="144" alt="Вера танцует в наушниках с закрытыми глазами, над ней летят ноты"> | <img src="docs/images/mini-vera-shy-loop.webp" width="108" height="144" alt="Вера краснеет и прикрывает лицо ладонями"> | <img src="docs/images/mini-vera-puzzled-loop.webp" width="108" height="144" alt="Вера склоняет голову набок и пожимает плечами"> |

| Спит | Прыгает | Приветствует |
| :---: | :---: | :---: |
| <img src="docs/images/mini-vera-sleep-loop.webp" width="108" height="144" alt="Вера спит на подушке, над ней поднимаются Zzz"> | <img src="docs/images/mini-vera-jump-loop.webp" width="108" height="144" alt="Вера подпрыгивает и приземляется"> | <img src="docs/images/mini-vera-greet-loop.webp" width="108" height="144" alt="Вера улыбается и машет рукой в знак приветствия"> |

| Ищет | Сидит на панели задач |
| :---: | :---: |
| <img src="ui/src/assets/vera-mini-search.webp" width="108" height="144" alt="Вера ищет с лупой"> | <img src="ui/src/assets/vera-mini-seated-legs.webp" width="108" height="144" alt="Вера сидит и болтает ногами"> |

<sub>Анимации здесь повторяются для демонстрации. В приложении приветствие, прыжок и реакции проигрываются при соответствующих событиях; сидя Вера двигает руками и ногами лишь время от времени.</sub>

Скажите **«Вера, ты лучшая!»**, и она может смутиться. Если не поймёт просьбу и попросит её уточнить, то может пожать плечами. Вера достаёт лупу во время поиска файлов или папок по имени, веб-поиска и чтения веб-страниц. Танец в наушниках включается, когда Windows сообщает о воспроизведении музыки в поддерживаемом настольном плеере, например **Spotify или Яндекс Музыке**. Вере не нужны ни звук, ни название трека. Голосовые из Telegram и обычный браузер не запускают танец, даже если во вкладке играет музыка.

Чтобы Вера не мешала работе, включите **Настройки → Общие → Мини-Вера → На панели задач**. Сначала она сидит слева на основной нижней панели, дышит, моргает и иногда машет рукой или болтает ногами. Нажмите на голову или корпус, чтобы открыть или скрыть чат. Когда в поддерживаемом проигрывателе играет музыка, Вера сидя надевает наушники и двигает руками. Перетащите её за голову вдоль панели или на другой монитор с нижней панелью. Место запоминается. Ноги не мешают нажимать на панель задач, а в полноэкранном режиме Вера скрывается. Можно также отключить самостоятельные занятия или скрыть виджет и вернуть его через трей. [Как устроены анимации](docs/mini-vera-art.md)

### Что умеет Вера

| Возможность | Как пользоваться |
| --- | --- |
| **Чат и голос** | Пишите, нажмите на микрофон, чтобы сказать одну фразу, или включите обращение по имени. Sherpa-ONNX распознаёт речь на компьютере, а Supertonic 3 озвучивает ответы одним из пяти штатных женских голосов. Текстовый чат работает без микрофона и голосовых моделей. |
| **Рабочая область чата** | Новый чат открывается с лаконичным приветствием. Shift+Enter добавляет строку; длинное сообщение можно редактировать в развёрнутом поле и свернуть его без потери черновика. Левая панель сессий и правая рабочая панель открываются и скрываются независимо. |
| **Форматирование ответов** | Читайте Markdown-таблицы, прокручивайте широкие таблицы по горизонтали и копируйте их Markdown или код с сохранением отступов. В готовых фрагментах поддерживаемых языков есть локальная подсветка синтаксиса; длинный или ещё генерируемый код остаётся читаемым обычным текстом. |
| **Работа с проектом** | Выберите папку и попросите: **«Напиши игру змейка на HTML»**. Вера умеет создать файл и открыть предпросмотр, не перезаписывая существующий `index.html`. Строка `../` ведёт на уровень выше, а из корня диска к списку дисков. Файлы можно искать по имени и расширению, даже с небольшой опечаткой или в транслите. Правила корневого `AGENTS.md` выбранной папки автоматически включаются в обычные запросы к модели, когда хватает контекста; его можно отключить для этой папки. Правила проекта не дают дополнительных полномочий. [Правила проекта и контекст](docs/session-context.md#русский) |
| **Терминал и браузер** | Скажите **«Открой терминал»**: рядом с чатом откроется CMD без подтверждения. Для выполнения команды через отдельный PowerShell агента разрешение по-прежнему нужно. Попросите Веру поискать в Google во встроенном браузере, перейти по ссылкам, вернуться назад, прокрутить страницу и переключить поддерживаемые разделы. Компактный снимок браузера сохраняет ссылки на элементы неизменившегося документа. Вера читает проверенные источники и сообщает, если страница недоступна. Некоторые исправимые ошибки инструмента допускают одну безопасную попытку восстановления, а не бесконечный повтор. [Работа с браузером](docs/browser.md) |
| **Навыки** | Напишите «Установи этот навык» и добавьте ссылку на публичный репозиторий GitHub. До установки Вера покажет исходный текст и коммит Git. Применяйте `@имя` разово, включайте навык в одном чате или по умолчанию во всех чатах. [Руководство](docs/skills.md#русский) |
| **Документы и заметки** | Читайте Word и переключайте листы Excel в правой панели без установки Office. В чате Вера может создать книгу, обновить диапазон ячеек или собрать презентацию с редактируемой диаграммой и вашей иллюстрацией. Рядом с чатом есть заметки, чек-листы и холст. [Примеры и ограничения форматов](docs/workflows.md#русский) |
| **Изображения и мультимодальность** | Вставьте в чат картинку или скриншот, распознайте текст через Windows OCR или анализируйте содержимое с совместимой моделью со зрением и её проектором. |
| **Память** | Скажите: **«Запомни, меня зовут Алиса»**, а потом спросите: **«Как меня зовут?»** Сессии, архив и история с поиском хранятся локально в SQLite, долгосрочные факты записываются в JSON. Вера также запоминает краткий контекст проектов. В памяти есть карта и список с поиском; факты можно закреплять и удалять. |
| **Windows и интернет** | Открывайте приложения, переключайте окна, управляйте музыкой и ставьте таймеры. Попробуйте **«Открой Spotify», «Громкость пять»** или **«Яркость 50%»**. Явные уровни громкости и яркости и запуск поддерживаемых приложений работают без модели. Числа 0–10 без знака процента означают десятибалльную шкалу; явно указанные проценты — процентную. Для яркости нужен экран с поддержкой управления яркостью Windows. Текущее время и дату Вера берёт из Windows, в веб-поиске приводит ссылки; можно назначить тематическую сводку или исследование по расписанию с доставкой DOCX в чат задачи. [Поиск приложений](docs/rust-discovery.md) · [Системные команды](docs/rust-tools.md#короткие-системные-команды--direct-system-commands) |
| **Таймеры** | Когда таймер зазвонит, нажмите **×** на его плашке в чате. Если включена фоновая активация по имени, скажите **«Вера, стоп таймер»**. Звонок прекратится, остальные таймеры останутся в расписании. |
| **Поиск приложений** | Небольшой индекс в памяти содержит ярлыки меню «Пуск», рабочего стола и регистрации Windows App Paths; обновляется по системным уведомлениям или резервному механизму. Вера запускает проверенные точные локальные цели, в том числе поддерживаемые ярлыки Steam, и уточняет при неоднозначности. Универсальный запуск UWP/AUMID и URI Epic не реализован. |
| **Инспектор контекста** | Заполненность контекста сессии видна и после перезапуска. Нажмите **Контекст**, чтобы увидеть схему и оценки токенов по источникам; **Исходный контекст** позволяет смотреть и копировать доступный текст. После перезапуска **Предпросмотр** восстанавливает текущие источники, а не оригинал прошлого запроса. [Инспектор контекста](docs/session-context.md#русский) |
| **Контекст и редактирование** | `/сжать` сокращает старые ходы до сохранённой сводки с защищёнными ссылками, распознанными ограничениями и точными поправками в порядке исходных реплик. Последние полные пары остаются дословными в пределах окна, оригинальная переписка не удаляется. Автосжатие выключено по умолчанию: после включения на индикаторе появляется адаптивный порог доступного входного бюджета. Для управляемой локальной модели есть окно «Авто» с учётом памяти. Редактирование старого сообщения откатывает диалог и отслеживаемые правки текста; **Отменить** вернёт их до отправки замены. [Что откатывается, а что нет](docs/session-rewind.md#русский) |
| **Хронология действий** | Раскройте группы, чтобы увидеть команду и ограниченный вывод во время работы. Публичный текст ответа появляется между группами в порядке выполнения; новые сохранённые ответы сохраняют этот порядок после перезапуска. Полные запросы инструментов и сырой вывод в историю чата не записываются. |
| **Длинные задачи** | `/план` показывает сохранённые подтверждения после отмены и перезапуска. `/продолжить` может заново проверить незавершённый план чтения в исходном контексте, но не повторяет команды и записи. Если из явно названных новых файлов остался ровно один, попросите создать оставшийся файл по согласованному плану. Вера проверяет контекст и наличие файлов и разрешает создать только недостающий файл без перезаписи. [Ограничения и примеры](docs/session-context.md#возвращение-к-незавершённой-задаче) |

<div align="center">

<a href="docs/images/chat-ru.webp"><img src="docs/images/chat-ru.webp" width="820" alt="Чат Веры на русском с таблицей сравнения и подсветкой синтаксиса примера Python"></a>

<sub>Пример беседы с Markdown-таблицей и кодом в дневной теме</sub>

</div>

<details>
<summary>Посмотреть новый стартовый экран</summary>

<a href="docs/images/welcome-ru.webp"><img src="docs/images/welcome-ru.webp" width="820" alt="Новый чат с портретом Веры и элементами управления локальной моделью в теме Обсидиан"></a>

</details>

### Настройки

В разделе **Настройки → Оформление → Язык интерфейса** можно выбрать русский или английский. Вместе с интерфейсом меняются встроенные командные фразы и язык голоса. Ваши сообщения и заметки не переводятся. Для распознавания речи Вера загружает модель только одного выбранного языка.

Настройки открываются компактным диалогом поверх чата, с боковой навигацией, поиском и кнопкой разворачивания. В разделе **Цветовая схема** доступны 60 тем с поиском (30 светлых и 30 тёмных). В **Оформление → Шрифт интерфейса** можно выбрать встроенный Inter, системный шрифт Windows, Arial, Tahoma, Verdana или Calibri. Скачивать шрифты из интернета не нужно. Разделы **Чат, Общие, Модель, Голос и Память** отвечают за размер и плотность сообщений, виджет, контекст и ресурсы, речь и сохранённые факты. Расписание открывается отдельно из левого меню. Обычные правки сохраняются автоматически; применение системного промпта и перезапуск модели остаются отдельными действиями.

В разделе **О программе** указана фактическая версия Vera, доступны описание релиза, помощь и ссылки проекта. Кнопка **Проверить** вручную сверяет версию с последним опубликованным релизом GitHub, но не скачивает и не устанавливает приложение. Обновления движка llama.cpp выполняются отдельно через **Дополнительно**.

**Чтобы экономить память при переписке**, оставьте в настройке **Когда озвучивать ответы** вариант **Только на голосовые запросы**. В сбалансированном профиле Вера начинает готовить синтез речи, когда вы нажимаете микрофон или зовёте её по имени, и освобождает память синтеза после трёх минут простоя. В экономном профиле синтез загружается по запросу и выгружается через минуту простоя. Если скрыть мини-Веру, её окно освобождается через 30 секунд; вернуть её можно из трея. [Замеры памяти](docs/idle-memory.md)

<details>
<summary>Посмотреть каталог цветовых схем</summary>

<a href="docs/images/settings-ru.webp"><img src="docs/images/settings-ru.webp" width="820" alt="Компактные настройки с поиском и каталогом тридцати светлых тем"></a>

</details>

[Подробнее об актуальных настройках](docs/settings-workspace.md)

### Запуск

Готовые сборки Windows находятся в [релизах](https://github.com/tripleguard/Vera/releases); возможности конкретной сборки указаны в описании её версии. Для запуска **актуальных исходников** нужны Windows x64, Git, Node.js 24, Rust с Cargo (MSVC), Microsoft C++ Build Tools с Windows SDK и WebView2 Runtime. Git нужен для получения исходников и контроля версий; Windows-приложение не требует Git Bash или WSL. В PowerShell:

```powershell
git clone https://github.com/tripleguard/Vera.git
cd Vera
npm --prefix ui ci
npm --prefix ui start
```

1. **Подключите модель.** Используйте локальную GGUF с llama.cpp или запустите Ollama / LM Studio на том же компьютере. Чтобы установить или обновить llama.cpp для Веры, откройте **Настройки → О программе → Дополнительно → Движок модели** и подтвердите установку в самой Вере. Обновление применяется после перезапуска; сначала завершите работу в терминале. Для Ollama или LM Studio включите **Настройки → Модель → Внешний LLM-сервер** и введите локальный адрес: например, `http://localhost:11434/v1` для Ollama или `http://localhost:1234/v1` для LM Studio. Если Вера предложит перезапуск, подтвердите его. Весов языковой модели в репозитории нет.
2. **Добавьте голос, если он нужен.** Исходники не содержат нативных голосовых библиотек и моделей речи. Подготовка Sherpa и Supertonic описана в [руководстве по голосу](docs/rust-voice.md). Команда `node scripts/fetch_english_asr.cjs` скачает и проверит модель английского распознавания, но не установит остальные компоненты. Начать можно и с текстового чата.

<details>
<summary>Где Вера ищет GGUF</summary>

При запуске из исходников положите GGUF в корень репозитория. Чтобы выбрать конкретный файл, закройте Веру, укажите абсолютный путь к нему в `model.path` в файле `%LOCALAPPDATA%\VeraDev\Vera\data\config.json` и откройте приложение снова. У установленной Rust-версии файл настроек находится в `%LOCALAPPDATA%\Vera\data\config.json`.

Если путь пустой или имеет значение `auto`, сначала проверяется базовая папка (корень репозитория при разработке; `resources/backend` рядом с исполняемым файлом в сборке), затем два родительских каталога по очереди. Вложенные папки не обходятся. В первой папке с подходящими файлами Вера выбирает первый `.gguf` по имени, пропуская имена с `mmproj` или `projector`. Для анализа изображений отдельно нужны совместимая модель со зрением и соответствующий ей проектор. [Код загрузки модели](ui/src-tauri/src/managed_llama.rs) · [Изображения и Windows OCR](docs/image-processing.md)

</details>

**Что остаётся на компьютере?** С локальной моделью и установленными голосовыми компонентами чат, распознавание и озвучивание работают на вашем ПК. История и память хранятся в профиле. Доступ в сеть нужен для браузера, веб-поиска, погоды, курсов валют, ручной проверки релиза на GitHub и скачивания компонентов. Для подключения модели принимается только адрес на этом же компьютере, а не адрес облачного провайдера. Интеграция с Telegram отключена.

### Для разработчиков

[Ядро на Rust](ui/src-tauri/vera-core/src/) отвечает за взаимодействие с моделью и выполнение инструментов. Через [Tauri](ui/src-tauri/src/) оно связано с интерфейсом на React и TypeScript в системном WebView2. Python-бэкенда и подключения к облачным провайдерам моделей нет. Поддерживаемая настольная платформа — Windows x64; заготовки под Linux не означают готовый порт. Штатное локальное распознавание русского и английского остаётся на Sherpa-ONNX, синтез — на Supertonic 3. TinyASR остаётся отдельным экспериментом и не входит в стандартную сборку. Его исполняемый модуль распознавания и веса моделей не включены в репозиторий. Из корня репозитория `npm --prefix ui run build` собирает интерфейс, `npm --prefix ui test` запускает тесты Rust, а `npm --prefix ui run test:renderer` проверяет интерфейс в отдельном профиле WebView2.

[Чат и проектные папки](docs/rust-chat.md) · [Контекст сессии](docs/session-context.md#русский) · [Терминал](docs/terminal.md) · [Браузер](docs/browser.md) · [Память](docs/rust-memory.md) · [Настройки](docs/settings-workspace.md) · [Сборка под Windows](docs/rust-distribution.md) · [Руководство со скриншотами](https://docs.agentvera.ru/)

[Лицензия MIT](LICENSE) © TripleGuard. У зависимостей и весов моделей свои лицензии.
