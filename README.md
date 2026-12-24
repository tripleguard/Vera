**English** · [Русский](README.ru.md)

<div align="center">
  <img src="ui/src/assets/vera-face.svg" width="72" height="72" alt="Vera logo">
  <h1>Vera</h1>
  <p><strong>A voice and text assistant for Windows that runs on your PC.</strong><br>
  Ask Vera to make a file, remember something for later, or set a timer without leaving the app you’re in.</p>
  <p><a href="#run-vera">Run Vera</a> · <a href="docs/">Project guides</a> · <a href="https://agentvera.ru/">Website</a> · <a href="https://github.com/tripleguard/Vera/releases/latest">Published release</a></p>
  <sub>Windows x64 &nbsp;·&nbsp; Rust + Tauri 2 &nbsp;·&nbsp; English &amp; Russian &nbsp;·&nbsp; 1.1.3 (source)</sub>
</div>

> This page describes the Rust app on `main`. The [v1.1.2 installer](https://github.com/tripleguard/Vera/releases/tag/v1.1.2) predates the Rust migration. To try the workspace, animations and language switch shown here, [run from source](#run-vera).

## Meet Mini Vera

Vera’s chibi character lives in a small floating window. Click her to open or hide the chat, drag her to move her, or right-click for a short run and jump. She turns her head towards the pointer, waves hello, listens while you speak and puts on glasses to work at her laptop. Leave her idle with autonomous activities enabled and she’ll yawn and fall asleep.

| Music | Shy | Puzzled |
| :---: | :---: | :---: |
| <img src="ui/src/assets/vera-mini-music.webp" width="108" height="144" alt="Vera dances in headphones with her eyes closed and notes above her"> | <img src="docs/images/mini-vera-shy-loop.webp" width="108" height="144" alt="Vera blushes and covers her face with her hands"> | <img src="docs/images/mini-vera-puzzled-loop.webp" width="108" height="144" alt="Vera tilts her head and shrugs"> |

| Sleep | Jump | Greeting |
| :---: | :---: | :---: |
| <img src="docs/images/mini-vera-sleep-loop.webp" width="108" height="144" alt="Vera sleeps on a pillow with floating Zzz"> | <img src="docs/images/mini-vera-jump-loop.webp" width="108" height="144" alt="Vera jumps into the air and lands"> | <img src="docs/images/mini-vera-greet-loop.webp" width="108" height="144" alt="Vera smiles and waves hello with one hand"> |

<sub>All six previews repeat so you can see the full animations. In the app, greetings, jumps and reactions play when triggered.</sub>

Say **“Vera, you’re the best!”** and she can blush. When she has to ask what you meant, she can shrug. The headphone dance starts when Windows reports music playing in a supported desktop player, such as **Spotify or Yandex Music**. It doesn’t listen to your audio or read track titles. Telegram voice messages and ordinary browser playback intentionally don’t trigger it, even if a browser tab is playing music.

You can turn off idle activities or hide the widget in **Settings → General**, and bring it back from the system tray. [How the animations work](docs/mini-vera-art.md)

## What you can do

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

<a href="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/4d1b519ae165d3f1b146854159008dbca94af423/public/vera-app.png"><img src="https://raw.githubusercontent.com/tripleguard/tripleguard.github.io/4d1b519ae165d3f1b146854159008dbca94af423/public/vera-app.png" width="820" alt="Vera chat window in the light Sakura theme, from the project website"></a>

<sub>Chat preview in the Sakura theme</sub>

</div>

## Make Vera yours

Start at **Settings → Appearance → Interface language** to switch between English and Russian. On a fresh profile the labels are **Настройки → Оформление → Язык интерфейса**. The choice applies to the interface, built-in command phrases and voice language; your messages and notes aren’t translated. Offline recognition loads one language model at a time.

Search across **Appearance, Chat, General, Model, Voice, Memory and Automation**. Choose from six themes, change message size and density, configure context size, CPU/GPU resources and sampling, test a microphone or speaker, and tune the voice speed or volume. Ordinary changes save automatically; actions such as applying a system prompt or restarting the model remain explicit.

<details>
<summary>See the settings overview</summary>

<img src="docs/images/settings-en.png" width="800" alt="The English settings overview in Vera, with search, Appearance, Chat, General, Model, Voice and Memory">

</details>

## Run Vera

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

## Under the hood

The [Rust core](ui/src-tauri/vera-core/src/) handles conversations with the model and executes tools; [Tauri](ui/src-tauri/src/) connects it to the React/TypeScript interface in the system WebView2. There is no Python backend. From the repository root, `npm --prefix ui run build` builds the renderer, `npm --prefix ui test` runs Rust tests, and `npm --prefix ui run test:renderer` checks the UI in an isolated WebView2 profile.

[Workspace and chat](docs/rust-chat.md) · [Terminal](docs/terminal.md) · [Browser](docs/browser.md) · [Memory](docs/rust-memory.md) · [Settings](docs/settings-workspace.md) · [Windows packaging](docs/rust-distribution.md) · [v1.1.2 documentation site](https://docs.agentvera.ru/)

[MIT license](LICENSE) © TripleGuard. Dependencies and model weights have their own licenses.
