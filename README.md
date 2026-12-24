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

[Run Vera](#run-vera) · [Project guides](docs/) · [Website](https://agentvera.ru/) · [Published release](https://github.com/tripleguard/Vera/releases/latest)

> This page describes the Rust app on `main`. The [v1.1.2 installer](https://github.com/tripleguard/Vera/releases/tag/v1.1.2) predates the Rust migration. To try the workspace, animations and language switch shown here, [run from source](#run-vera).

### Meet Mini Vera

Vera’s chibi character lives in a small floating window. Click her to open or hide the chat, drag her to move her, or right-click for a short run and jump. She turns her head towards the pointer, waves hello, listens while you speak and puts on glasses to work at her laptop. Leave her idle with autonomous activities enabled and she’ll yawn and fall asleep.

| Music | Shy | Puzzled |
| :---: | :---: | :---: |
| <img src="ui/src/assets/vera-mini-music.webp" width="108" height="144" alt="Vera dances in headphones with her eyes closed and notes above her"> | <img src="docs/images/mini-vera-shy-loop.webp" width="108" height="144" alt="Vera blushes and covers her face with her hands"> | <img src="docs/images/mini-vera-puzzled-loop.webp" width="108" height="144" alt="Vera tilts her head and shrugs"> |

| Sleep | Jump | Greeting |
| :---: | :---: | :---: |
| <img src="docs/images/mini-vera-sleep-loop.webp" width="108" height="144" alt="Vera sleeps on a pillow with floating Zzz"> | <img src="docs/images/mini-vera-jump-loop.webp" width="108" height="144" alt="Vera jumps into the air and lands"> | <img src="docs/images/mini-vera-greet-loop.webp" width="108" height="144" alt="Vera smiles and waves hello with one hand"> |

<sub>All six previews repeat so you can see the full animations. In the app, greetings, jumps and reactions play when triggered.</sub>

Say **“Vera, you’re the best!”** and she can blush. When she has to ask what you meant, she can shrug. During a web search or while reading a web page, Vera takes out her magnifying glass. The headphone dance starts when Windows reports music playing in a supported desktop player, such as **Spotify or Yandex Music**. It doesn’t listen to your audio or read track titles. Telegram voice messages and ordinary browser playback intentionally don’t trigger it, even if a browser tab is playing music.

You can turn off idle activities or hide the widget in **Settings → General**, and bring it back from the system tray. [How the animations work](docs/mini-vera-art.md)

### What you can do

| In Vera | Try it |
| --- | --- |
| **Chat and voice** | Type, click the microphone for one phrase, or enable wake-by-name. Sherpa-ONNX recognizes speech on-device; Supertonic 3 reads replies with a choice of five stock female voices. Text chat still works without a microphone or voice models. |
| **Project workspace** | Select a folder and ask **“Make a Snake game in HTML.”** Vera can navigate subfolders, create and edit files, and preview a local page. A new standalone HTML artifact gets a free filename instead of overwriting `index.html`. Follow the plan and select a line of tool output or copy the whole log. |
| **Terminal and browser** | Work alongside the chat in a real CMD terminal (ConPTY) or open the built-in browser and ask for a summary of the current tab. The agent’s project PowerShell is separate from your CMD; running a command there requires confirmation. |
| **Documents and notes** | Attach a file to discuss it, read documents, or create a report, spreadsheet or slide deck. Use notes, checklists and the drawing canvas alongside the chat. The `@documents`, `@presentations` and `@browser` skills give Vera task-specific instructions. |
| **Images and vision** | Paste an image or screenshot into the chat, extract text with Windows OCR or analyze visual content using a compatible vision model and its matching projector. |
| **Memory** | Say **“Remember that my name is Alice,”** then ask **“What is my name?”** Chat sessions, archives and searchable history are stored locally in SQLite; longer-lived facts are kept in JSON. Vera can also remember compact project context. Search the memory map or list, pin a fact or remove it. |
| **Windows and the web** | Open and focus applications, manage windows, control music and volume, or say **“Set a timer for five minutes.”** Manage reminders and recurring tasks. When you need online information, Vera can search the web with source links, check the weather or look up exchange rates. |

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

For packaged Windows builds, see [Releases](https://github.com/tripleguard/Vera/releases) and read the notes for that tag. To run **the current source**, use Windows x64, Git, Node.js 24, Rust with Cargo (MSVC toolchain), Microsoft C++ Build Tools with the Windows SDK, and the WebView2 Runtime. In PowerShell:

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

[Workspace and chat](docs/rust-chat.md) · [Terminal](docs/terminal.md) · [Browser](docs/browser.md) · [Memory](docs/rust-memory.md) · [Settings](docs/settings-workspace.md) · [Windows packaging](docs/rust-distribution.md) · [v1.1.2 documentation site](https://docs.agentvera.ru/)

[MIT license](LICENSE) © TripleGuard. Dependencies and model weights have their own licenses.

---

## Русский

[English](#english) · **Русский**

**Голосовая и текстовая помощница для Windows. Работает на вашем компьютере.**

Попросите Веру создать файл, запомнить важную деталь или поставить таймер, не отвлекаясь от работы.

[Запустить Веру](#запуск) · [Документация проекта](docs/) · [Сайт](https://agentvera.ru/) · [Опубликованный релиз](https://github.com/tripleguard/Vera/releases/latest)

> Здесь описана Rust-версия из ветки `main`. [Установщик v1.1.2](https://github.com/tripleguard/Vera/releases/tag/v1.1.2) вышел до перехода на Rust. Чтобы попробовать рабочую панель, анимации и переключение языка из этого README, [запустите Веру из исходников](#запуск).

### Знакомьтесь: мини-Вера

Чиби-Вера живёт в небольшом плавающем окне на рабочем столе. Щёлкните по ней, чтобы открыть или скрыть чат, перетащите на удобное место, а правой кнопкой отправьте на короткую пробежку с прыжком. Вера поворачивает голову к курсору, машет рукой, слушает вас, а за работой надевает очки и достаёт ноутбук. Если включены самостоятельные занятия, после долгого бездействия она зевает и засыпает.

| Слушает музыку | Смущается | Недоумевает |
| :---: | :---: | :---: |
| <img src="ui/src/assets/vera-mini-music.webp" width="108" height="144" alt="Вера танцует в наушниках с закрытыми глазами, над ней летят ноты"> | <img src="docs/images/mini-vera-shy-loop.webp" width="108" height="144" alt="Вера краснеет и прикрывает лицо ладонями"> | <img src="docs/images/mini-vera-puzzled-loop.webp" width="108" height="144" alt="Вера склоняет голову набок и пожимает плечами"> |

| Спит | Прыгает | Приветствует |
| :---: | :---: | :---: |
| <img src="docs/images/mini-vera-sleep-loop.webp" width="108" height="144" alt="Вера спит на подушке, над ней поднимаются Zzz"> | <img src="docs/images/mini-vera-jump-loop.webp" width="108" height="144" alt="Вера подпрыгивает и приземляется"> | <img src="docs/images/mini-vera-greet-loop.webp" width="108" height="144" alt="Вера улыбается и машет рукой в знак приветствия"> |

<sub>Все шесть анимаций здесь повторяются для демонстрации. В приложении приветствие, прыжок и реакции проигрываются при соответствующих событиях.</sub>

Скажите **«Вера, ты лучшая!»**, и она может смутиться. Если не поймёт просьбу и попросит её уточнить, то может пожать плечами. Во время поиска в интернете или чтения веб-страницы Вера достаёт лупу. Танец в наушниках включается, когда Windows сообщает о воспроизведении музыки в поддерживаемом настольном плеере, например **Spotify или Яндекс Музыке**. Вере не нужны ни звук, ни название трека. Голосовые из Telegram и обычный браузер не запускают танец, даже если во вкладке играет музыка.

Самостоятельные занятия и сам виджет можно выключить в **Настройки → Общие**, а вернуть мини-Веру можно через значок в трее. [Как устроены анимации](docs/mini-vera-art.md)

### Что умеет Вера

| Возможность | Как пользоваться |
| --- | --- |
| **Чат и голос** | Пишите, нажмите на микрофон, чтобы сказать одну фразу, или включите обращение по имени. Sherpa-ONNX распознаёт речь на компьютере, а Supertonic 3 озвучивает ответы одним из пяти штатных женских голосов. Текстовый чат работает без микрофона и голосовых моделей. |
| **Работа с проектом** | Выберите папку и попросите: **«Напиши игру змейка на HTML»**. Вера умеет переходить между подпапками, создавать и править файлы, открывать предпросмотр локальной страницы. Для новой самостоятельной HTML-страницы она подберёт свободное имя, не перезаписывая существующий `index.html`. В чате виден план задачи; в логах можно выделить нужную строку или скопировать весь журнал. |
| **Терминал и браузер** | Откройте рядом с чатом настоящий CMD (ConPTY) или попросите Веру пересказать текущую вкладку встроенного браузера. PowerShell, в котором работает агент, отделён от вашего CMD; запуск каждой команды в нём требует подтверждения. |
| **Документы и заметки** | Приложите файл к сообщению, попросите прочитать документ, подготовить отчёт, таблицу или презентацию. В чате под рукой заметки, чек-листы и холст для рисунков. У навыков `@documents`, `@presentations` и `@browser` свои инструкции по работе с задачами. |
| **Изображения и мультимодальность** | Вставьте в чат картинку или скриншот, распознайте текст через Windows OCR или анализируйте содержимое с совместимой моделью со зрением и её проектором. |
| **Память** | Скажите: **«Запомни, меня зовут Алиса»**, а потом спросите: **«Как меня зовут?»** Сессии, архив и история с поиском хранятся локально в SQLite, долгосрочные факты записываются в JSON. Вера также запоминает краткий контекст проектов. В памяти есть карта и список с поиском; факты можно закреплять и удалять. |
| **Windows и интернет** | Открывайте приложения, переключайтесь между окнами, управляйте музыкой и громкостью или скажите: **«Поставь таймер на пять минут»**. Есть напоминания и повторяющиеся задачи. Вера может найти информацию в сети и показать ссылки на источники, проверить погоду или курс валют. |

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

Готовые сборки Windows находятся в [релизах](https://github.com/tripleguard/Vera/releases); возможности конкретной сборки указаны в описании её версии. Для запуска **актуальных исходников** нужны Windows x64, Git, Node.js 24, Rust с Cargo (MSVC), Microsoft C++ Build Tools с Windows SDK и WebView2 Runtime. В PowerShell:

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

[Чат и проектные папки](docs/rust-chat.md) · [Терминал](docs/terminal.md) · [Браузер](docs/browser.md) · [Память](docs/rust-memory.md) · [Настройки](docs/settings-workspace.md) · [Сборка под Windows](docs/rust-distribution.md) · [Сайт документации релиза 1.1.2](https://docs.agentvera.ru/)

[Лицензия MIT](LICENSE) © TripleGuard. У зависимостей и весов моделей свои лицензии.
