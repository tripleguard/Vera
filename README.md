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

Prefer to keep her out of the way? In **Settings → General → Mini-Vera**, turn on **Sit on the taskbar**. She starts at the left of the primary bottom taskbar, breathes and blinks, and occasionally waves or swings her legs. Drag her by the head along the taskbar or onto another supported monitor; Vera remembers the seat. Clicks through her feet reach the taskbar, and she hides during fullscreen use. You can also switch off idle activities or hide the widget and bring it back from the tray. [How the animations work](docs/mini-vera-art.md)

### What you can do

| In Vera | Try it |
| --- | --- |
| **Chat and voice** | Type, click the microphone for one phrase, or enable wake-by-name. Sherpa-ONNX recognizes speech on-device; Supertonic 3 reads replies with a choice of five stock female voices. Text chat still works without a microphone or voice models. |
| **Project workspace** | Select a folder and ask **“Make a Snake game in HTML.”** Vera can navigate, write files and preview the page without overwriting an existing `index.html`. Use `../` to go up a folder or pick a drive. Looking for a file? Give its name or extension; local search tolerates small typos and transliteration. |
| **Terminal and browser** | Say **“Open terminal”** to open the built-in CMD next to chat without a confirmation dialog. Running a command through the agent’s separate PowerShell still requires approval. To read a web page instead, open it in the built-in browser and ask for a summary. |
| **Office and notes** | Preview Word documents and switch between Excel sheets in the right panel, without Office. Ask Vera to create a workbook, update a range, or make a presentation with native charts and local pictures. Keep notes, checklists and sketches alongside the chat. [Examples and format limits](docs/workflows.md#english) |
| **Images and vision** | Paste an image or screenshot into the chat, extract text with Windows OCR or analyze visual content using a compatible vision model and its matching projector. |
| **Memory** | Say **“Remember that my name is Alice,”** then ask **“What is my name?”** Chat sessions, archives and searchable history are stored locally in SQLite; longer-lived facts are kept in JSON. Vera can also remember compact project context. Search the memory map or list, pin a fact or remove it. |
| **Windows and the web** | Open apps, switch windows, control music and set timers. Ask for the local time or date directly from Windows, or search the web with source links. For a daily topic digest, give Vera a time; a scheduled research task can deliver a DOCX in its own chat. |
| **Context and editing** | The session’s context meter survives a restart. Type `/compact` to condense older turns into one concise narrative summary, shown by an inline checkpoint marker; recent complete user/assistant pairs stay verbatim when they fit, and the original chat remains intact. Managed local models also support a memory-aware Auto context limit. Edit an earlier message to rewind the conversation and tracked text edits; **Cancel** restores them before you send a replacement. [What rewinds and what doesn’t](docs/session-rewind.md#english) |

<div align="center">

<a href="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/695095ee636f1f984b997fb1beb14be77b1d5f25/public/vera-app-en.webp"><img src="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/695095ee636f1f984b997fb1beb14be77b1d5f25/public/vera-app-en.webp" width="820" alt="Vera chat in English, with the session sidebar and workspace picker in the Sakura theme"></a>

<sub>Chat preview in the Sakura theme</sub>

</div>

### Make Vera yours

Start at **Settings → Appearance → Interface language** to switch between English and Russian. On a fresh profile the labels are **Настройки → Оформление → Язык интерфейса**. The choice applies to the interface, built-in command phrases and voice language; your messages and notes aren’t translated. Offline recognition loads one language model at a time.

Search across **Appearance, Chat, General, Model, Voice, Memory and Automation**. Choose from six themes, change message size and density, configure context size, CPU/GPU resources and sampling, test a microphone or speaker, and tune the voice speed or volume. Ordinary changes save automatically; actions such as applying a system prompt or restarting the model remain explicit.

<details>
<summary>See the settings overview</summary>

<img src="docs/images/settings-en.png" width="800" alt="The English settings overview in Vera, with search, Appearance, Chat, General, Model, Voice and Memory">

</details>

### Run Vera

For packaged Windows builds, see [Releases](https://github.com/tripleguard/Vera/releases) and read the notes for that tag. To run **the current source**, use Windows x64, Git, Node.js 24, Rust with Cargo (MSVC toolchain), Microsoft C++ Build Tools with the Windows SDK, and the WebView2 Runtime. Git is for source checkout and version control; the Windows app does not require Git Bash or WSL. In PowerShell:

```powershell
git clone https://github.com/tripleguard/Vera.git
cd Vera
npm --prefix ui ci
npm --prefix ui start
```

1. **Connect a model.** Use a local GGUF with llama.cpp (the runtime can be installed from the status bar), or run Ollama / LM Studio on the same PC. For the latter, enable **Settings → Model → External LLM server** and enter its local address, e.g. `http://localhost:11434/v1` for Ollama or `http://localhost:1234/v1` for LM Studio. Apply a restart if prompted. Model weights aren’t bundled in the repository.
2. **Add voice if you want it.** A source checkout doesn’t include the native voice libraries or speech models. See [voice setup](docs/rust-voice.md) for Sherpa and Supertonic. For English recognition, `node scripts/fetch_english_asr.cjs` fetches and verifies the English model; it doesn’t install the rest of the voice stack. You can start with text alone.

<details>
<summary>How Vera finds your GGUF</summary>

For a source run, put your GGUF in the repository root. To select a specific file, close Vera, set `model.path` to its absolute path in `%LOCALAPPDATA%\VeraDev\Vera\data\config.json` and reopen it. The installed Rust app uses `%LOCALAPPDATA%\Vera\data\config.json` instead.

With an empty path or `auto`, Vera checks the runtime’s search root (the repository in development; `resources/backend` beside the executable in a packaged build), then its parent and grandparent, without scanning subfolders. In the first directory with matches, she chooses the first eligible `.gguf` in filename order, ignoring names containing `mmproj` or `projector`. For image understanding, a compatible vision model and its matching projector are separate requirements. [Model loading code](ui/src-tauri/src/managed_llama.rs) · [Images and Windows OCR](docs/image-processing.md)

</details>

**What stays local?** With a local model and the voice assets installed, chat, speech recognition and synthesis run on your PC. History and memory stay in your profile. Browsing, web search, weather, exchange rates and component downloads need network access. The model connection accepts a loopback address, not a hosted cloud provider. Telegram integration is disabled.

### Under the hood

The [Rust core](ui/src-tauri/vera-core/src/) handles conversations with the model and executes tools; [Tauri](ui/src-tauri/src/) connects it to the React/TypeScript interface in the system WebView2. There is no Python backend. From the repository root, `npm --prefix ui run build` builds the renderer, `npm --prefix ui test` runs Rust tests, and `npm --prefix ui run test:renderer` checks the UI in an isolated WebView2 profile.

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

Чтобы Вера не мешала работе, включите **Настройки → Общие → Мини-Вера → На панели задач**. Сначала она сидит слева на основной нижней панели, дышит, моргает и иногда машет рукой или болтает ногами. Перетащите её за голову вдоль панели или на другой монитор с нижней панелью. Место запоминается. Ноги не мешают нажимать на панель задач, а в полноэкранном режиме Вера скрывается. Можно также отключить самостоятельные занятия или скрыть виджет и вернуть его через трей. [Как устроены анимации](docs/mini-vera-art.md)

### Что умеет Вера

| Возможность | Как пользоваться |
| --- | --- |
| **Чат и голос** | Пишите, нажмите на микрофон, чтобы сказать одну фразу, или включите обращение по имени. Sherpa-ONNX распознаёт речь на компьютере, а Supertonic 3 озвучивает ответы одним из пяти штатных женских голосов. Текстовый чат работает без микрофона и голосовых моделей. |
| **Работа с проектом** | Выберите папку и попросите: **«Напиши игру змейка на HTML»**. Вера умеет создать файл и открыть предпросмотр, не перезаписывая существующий `index.html`. Строка `../` ведёт на уровень выше, а из корня диска к списку дисков. Файлы можно искать по имени и расширению, даже с небольшой опечаткой или в транслите. |
| **Терминал и браузер** | Скажите **«Открой терминал»**: рядом с чатом откроется CMD без подтверждения. Для выполнения команды через отдельный PowerShell агента разрешение по-прежнему нужно. А чтобы прочитать веб-страницу, откройте её во встроенном браузере и попросите Веру пересказать текст. |
| **Документы и заметки** | Читайте Word и переключайте листы Excel в правой панели без установки Office. В чате Вера может создать книгу, обновить диапазон ячеек или собрать презентацию с редактируемой диаграммой и вашей иллюстрацией. Рядом с чатом есть заметки, чек-листы и холст. [Примеры и ограничения форматов](docs/workflows.md#русский) |
| **Изображения и мультимодальность** | Вставьте в чат картинку или скриншот, распознайте текст через Windows OCR или анализируйте содержимое с совместимой моделью со зрением и её проектором. |
| **Память** | Скажите: **«Запомни, меня зовут Алиса»**, а потом спросите: **«Как меня зовут?»** Сессии, архив и история с поиском хранятся локально в SQLite, долгосрочные факты записываются в JSON. Вера также запоминает краткий контекст проектов. В памяти есть карта и список с поиском; факты можно закреплять и удалять. |
| **Windows и интернет** | Открывайте приложения, переключайте окна, управляйте музыкой и ставьте таймеры. Текущее время и дату Вера берёт из Windows, а для веб-поиска приводит ссылки. Можно назначить ежедневную тематическую сводку или поручить исследование по расписанию с доставкой DOCX в чат задачи. |
| **Контекст и редактирование** | Заполненность контекста сессии видна и после перезапуска. Команда `/сжать` превращает старые ходы в единый связный текст; она раскрывается прямо в чате. Последние полные пары «запрос + ответ» сохраняются дословно в пределах окна, оригинальная переписка не удаляется. Для управляемой локальной модели доступен выбор окна «Авто» с учётом памяти. Нажмите редактирование старого сообщения, чтобы откатить диалог и отслеживаемые правки текста; **Отменить** вернёт их до отправки замены. [Что откатывается, а что нет](docs/session-rewind.md#русский) |

<div align="center">

<a href="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/4d1b519ae165d3f1b146854159008dbca94af423/public/vera-app.png"><img src="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/4d1b519ae165d3f1b146854159008dbca94af423/public/vera-app.png" width="820" alt="Предпросмотр окна чата в светлой теме Sakura с сайта проекта Vera"></a>

<sub>Предпросмотр чата в теме Sakura</sub>

</div>

### Настройки

В разделе **Настройки → Оформление → Язык интерфейса** можно выбрать русский или английский. Вместе с интерфейсом меняются встроенные командные фразы и язык голоса. Ваши сообщения и заметки не переводятся. Для распознавания речи Вера загружает модель только одного выбранного языка.

Поиск охватывает все семь разделов: **Оформление, Чат, Общие, Модель, Голос, Память и Автоматизация**. Можно выбрать одну из шести тем, поменять размер и плотность сообщений, настроить контекст, ресурсы CPU/GPU и параметры генерации, проверить микрофон или динамики, подобрать скорость и громкость речи. Обычные правки сохраняются автоматически. Применение нового системного промпта и перезапуск модели остаются отдельными действиями.

<details>
<summary>Посмотреть экран настроек</summary>

<img src="docs/images/settings-ru.png" width="800" alt="Экран настроек Веры с поиском и семью разделами: от оформления и чата до памяти и автоматизации">

</details>

### Запуск

Готовые сборки Windows находятся в [релизах](https://github.com/tripleguard/Vera/releases); возможности конкретной сборки указаны в описании её версии. Для запуска **актуальных исходников** нужны Windows x64, Git, Node.js 24, Rust с Cargo (MSVC), Microsoft C++ Build Tools с Windows SDK и WebView2 Runtime. Git нужен для получения исходников и контроля версий; Windows-приложение не требует Git Bash или WSL. В PowerShell:

```powershell
git clone https://github.com/tripleguard/Vera.git
cd Vera
npm --prefix ui ci
npm --prefix ui start
```

1. **Подключите модель.** Используйте локальную GGUF с llama.cpp (среда запуска устанавливается из строки состояния) или запустите Ollama / LM Studio на том же компьютере. Во втором случае включите **Настройки → Модель → Внешний LLM-сервер** и введите локальный адрес: например, `http://localhost:11434/v1` для Ollama или `http://localhost:1234/v1` для LM Studio. Если Вера предложит перезапуск, подтвердите его. Весов языковой модели в репозитории нет.
2. **Добавьте голос, если он нужен.** Исходники не содержат нативных голосовых библиотек и моделей речи. Подготовка Sherpa и Supertonic описана в [руководстве по голосу](docs/rust-voice.md). Команда `node scripts/fetch_english_asr.cjs` скачает и проверит модель английского распознавания, но не установит остальные компоненты. Начать можно и с текстового чата.

<details>
<summary>Где Вера ищет GGUF</summary>

При запуске из исходников положите GGUF в корень репозитория. Чтобы выбрать конкретный файл, закройте Веру, укажите абсолютный путь к нему в `model.path` в файле `%LOCALAPPDATA%\VeraDev\Vera\data\config.json` и откройте приложение снова. У установленной Rust-версии файл настроек находится в `%LOCALAPPDATA%\Vera\data\config.json`.

Если путь пустой или имеет значение `auto`, сначала проверяется базовая папка (корень репозитория при разработке; `resources/backend` рядом с исполняемым файлом в сборке), затем два родительских каталога по очереди. Вложенные папки не обходятся. В первой папке с подходящими файлами Вера выбирает первый `.gguf` по имени, пропуская имена с `mmproj` или `projector`. Для анализа изображений отдельно нужны совместимая модель со зрением и соответствующий ей проектор. [Код загрузки модели](ui/src-tauri/src/managed_llama.rs) · [Изображения и Windows OCR](docs/image-processing.md)

</details>

**Что остаётся на компьютере?** С локальной моделью и установленными голосовыми компонентами чат, распознавание и озвучивание работают на вашем ПК. История и память хранятся в профиле. Доступ в сеть нужен для браузера, веб-поиска, погоды, курсов валют и скачивания компонентов. Для подключения модели принимается только адрес на этом же компьютере, а не адрес облачного провайдера. Интеграция с Telegram отключена.

### Для разработчиков

[Ядро на Rust](ui/src-tauri/vera-core/src/) отвечает за взаимодействие с моделью и выполнение инструментов. Через [Tauri](ui/src-tauri/src/) оно связано с интерфейсом на React и TypeScript в системном WebView2. Python-бэкенда нет. Из корня репозитория `npm --prefix ui run build` собирает интерфейс, `npm --prefix ui test` запускает тесты Rust, а `npm --prefix ui run test:renderer` проверяет интерфейс в отдельном профиле WebView2.

[Чат и проектные папки](docs/rust-chat.md) · [Контекст сессии](docs/session-context.md#русский) · [Терминал](docs/terminal.md) · [Браузер](docs/browser.md) · [Память](docs/rust-memory.md) · [Настройки](docs/settings-workspace.md) · [Сборка под Windows](docs/rust-distribution.md) · [Руководство со скриншотами](https://docs.agentvera.ru/)

[Лицензия MIT](LICENSE) © TripleGuard. У зависимостей и весов моделей свои лицензии.
