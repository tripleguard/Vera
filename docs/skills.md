# Навыки Веры · Vera skills

[По-русски](#русский) · [English](#english)

## Русский

Навык — это файл `SKILL.md` с инструкциями для модели. Это не плагин: он не добавляет команды, не запускает код и не обучает модель. Ниже описана версия из исходников, а не все ранее выпущенные установщики. Сторонние навыки не входят в комплект Vera: вы сами выбираете и подтверждаете установку.

### Добавить

1. Напишите в чате: **«Установи этот навык»**, добавив ссылку вида `https://github.com/owner/repository` (замените owner/repository на адрес нужного репозитория). Также можно открыть **Навыки → Добавить**, вставить ссылку на публичный репозиторий или его папку, выбрать локальный `SKILL.md` либо написать текст. При выборе локальной папки читается только корневой `SKILL.md`. Файл можно также прикрепить к сообщению с просьбой установить навык.
2. Если в репозитории несколько навыков, выберите нужную папку, например `skills/short-notes`. Проверьте текст, сведения об источнике, зафиксированный коммит Git и список файлов. Вера не исполняет команды установки из README. **Отмена** оставляет каталог без изменений.
3. Подтвердите установку. Навык появится в панели и в подсказках при вводе `@`, без перезапуска модели. Для разовой задачи напишите `@short-notes <запрос>` (если ранее добавили пример ниже). Чтобы пользоваться им дальше в том же чате, попросите «Включи short-notes до конца этого диалога» или выберите **Применить к чату**. Режимы зависят от навыка. `/short-notes off` снимает выбор в этом чате, не удаляя навык.

Для общего режима напишите **«Включи short-notes во всех чатах»**. Навык применяется к существующим и новым чатам после перезапуска, кроме диалогов с собственным выбором или явным отказом. Его тело попадает в запрос один раз; остальные установленные навыки контекст не занимают. Разовый `@имя` приоритетнее выбора чата, выбор чата приоритетнее общего. В панели навыков можно вернуть чату общий режим. **«Выключи short-notes во всех чатах»** снимает общий выбор, но не удаляет навык и не стирает отдельные настройки чатов.

### Файлы, обновление и ограничения

- Для GitHub нужен интернет только при получении или обновлении пакета. Для уже установленного навыка GitHub, Git, npm и отдельный сервер не нужны. Нужна ли конкретной задаче сеть, определяется её инструментами, а не установкой.
- Импортируются `SKILL.md`, поддерживаемые уведомления о лицензии, текстовые `references/` (Markdown, TXT, JSON, CSV) и изображения `assets/` (PNG, JPEG, WebP). Справка читается по запросу, а не вкладывается целиком в каждый промпт. Инструкции самого выбранного навыка не урезаются молча: если они не помещаются в окно модели, Вера сообщает об этом до генерации. Увеличьте контекст или выберите более короткий навык. Наличие изображения не означает, что текстовая модель видит его содержимое.
- Пределы пакета: 32 файла, до 1 МиБ суммарно, 64 КиБ на `SKILL.md` и 256 КиБ на отдельный ресурс. Приватные репозитории, архивы, хуки и исполняемые скрипты не поддерживаются. Если навыку нужен сторонний CLI или сервис, импорт инструкций не установит его.
- Обновление запускает пользователь. До записи можно сверить новый текст, изменённые файлы и отпечаток. В панели навыка можно отключить его, вернуться к предыдущей сохранённой версии или удалить его. После смены версии выберите навык в чате заново.
- Вручную добавленные `Vera/skills/<имя>/SKILL.md` по-прежнему читаются. Новый импорт не перезаписывает навык с занятым именем. Если имя старого файла совпадает со встроенным навыком, Вера показывает предупреждение и использует встроенный навык; старый файл не удаляется. Сетевой пакет не может включить для себя автоподбор: его выбирает пользователь. Управляемые пакеты хранятся отдельно в `Vera/skills-state/`. Не редактируйте их вручную: при чтении проверяются сохранённые байты.

Пример своего `SKILL.md`:

```markdown
---
name: short-notes
description: >
  Превращает заметку в три коротких пункта.
---

Сохрани исходные имена и числа. Сначала назови решение, затем причину и следующий шаг.
```

У новых **поведенческих** навыков отсутствие `allowed-tools` не меняет штатные ограничения задачи; пустой список не разрешает инструменты. Явный список может только сузить доступ. Для старого файла без списка сохраняется прежнее поведение. Проверяйте источники: текст навыка влияет на ответы модели.

## English

A skill is a `SKILL.md` file with instructions for the model. It does not install an executable plugin, add tools, or train the model. This guide describes the source version, not every published installer. Third-party skills are not bundled with Vera; you choose and approve each installation.

### Add and use a skill

1. Ask **“Install this skill”** with a link such as `https://github.com/owner/repository` (replace owner/repository with the intended repository), or open **Skills → Add skill**. Enter a public GitHub repository or folder, select a local `SKILL.md`, or write your own. A local folder import reads only its root `SKILL.md`. You can also attach `SKILL.md` to an installation request.
2. If the repository contains multiple skills, select a folder, such as `skills/short-notes`. Review the instructions, pinned Git commit and file list. Vera does not run README installation commands. Cancel to leave the catalog unchanged.
3. Confirm to make the skill available in the catalog and `@` autocomplete. Use `@short-notes <request>` for one turn after adding the example above, or **Apply to chat** to keep using it in that conversation. You can say “Enable short-notes for this chat.” `/short-notes off` ends chat mode without uninstalling the skill.

Say **“Enable short-notes for all chats”** to set a default for existing and new conversations. It survives restart. A chat may opt out or choose a different skill; use the skills panel to resume inheritance. Priority: an explicit `@name` for one turn, then a chat-specific selection, then the global choice. Only one skill body is sent. **“Disable short-notes for all chats”** removes the global default without deleting the package or changing chat-specific choices.

### Resources and updates

GitHub is needed for fetching and updating public packages, not for using previously installed instructions. No Git, npm, or skill server is required. A particular task may still need a network-enabled tool.

A package may contain `SKILL.md`, recognized license notices, text references (Markdown, TXT, JSON, CSV) and image assets (PNG, JPEG, WebP). References are read on demand. If the selected skill instructions do not fit the model window, Vera stops before inference rather than silently truncating them. Increase the context window or select a smaller skill. A text-only model cannot view an image simply because it is in the package. Limits are 32 files and 1 MiB per package, 64 KiB for the skill and 256 KiB for a resource. Private repos, ZIPs, hooks and executable extensions are not supported. An external CLI mentioned by a skill is not installed.

Updates are manual and require a new review. Inspect the changed files and exact revision, roll back to the previous stored version, disable, or remove a skill from its detail view. Select the skill again after a version change. Legacy files under `Vera/skills/<name>/SKILL.md` remain readable; managed packages live separately under `Vera/skills-state/`. Do not edit the managed store directly.

A conflicting old file does not shadow a built-in skill: Vera reports the name collision and leaves the file alone. Imported packages cannot enable automatic activation for themselves. For a new **behavior** skill, omitting `allowed-tools` preserves the task’s normal permissions; an empty list denies tools. An explicit list only restricts access. Old manually installed skills retain their previous behavior. Review the source before installation: its instructions affect model responses.

## Проверки разработчика / Developer checks

From the repository root, `npm --prefix ui run test:renderer` builds the native smoke app and runs the offline UI suite, including a real temporary profile and RU/EN reviews. Run the core separately with `cargo test --profile smoke --locked --manifest-path ui/src-tauri/Cargo.toml --workspace`.

Optional checks after the renderer build (PowerShell from `ui/`):

```powershell
# Live GitHub. Requires public GitHub access and sufficient anonymous rate limit.
$env:VERA_SKILLS_LIVE_GITHUB='1'
$env:VERA_SKILLS_LIVE_REFERENCE='1'
node ../scripts/run_native_tests.cjs tests/skills-github-chat.smoke.cjs

# Warm metadata IPC calls across 0, 10, 50 and 100 synthetic skills.
$env:VERA_SKILLS_CATALOG_BENCH='1'
node ../scripts/run_native_tests.cjs tests/skills-catalog-benchmark.smoke.cjs

# Actual local model. Choose a device from llama-server.exe --list-devices.
$env:VERA_SKILLS_GGUF='D:\Models\your-model.gguf'
$env:VERA_SKILLS_DEVICE='Vulkan1'
$env:VERA_SKILLS_NGL='10'
# Optional: add true Ponytail and a cross-chat/restart check (the suite verifies the file hash).
$env:VERA_SKILLS_PONYTAIL='C:\path\to\reviewed\SKILL.md' # DietrichGebert/ponytail:skills/ponytail @ c0184881
$env:VERA_SKILLS_GLOBAL='1'
node ../scripts/run_native_tests.cjs tests/skills-local-model.smoke.cjs
```

The optional `VERA_SKILLS_PONYTAIL` path enables the pinned Ponytail mode/read/off probe using the original `skills/ponytail/SKILL.md` at commit `c01848810e995f356b91dfcf5d1d24fa8c5dda67` (the fixture verifies its SHA-256). These checks do not install a skill into the ordinary user profile. An opt-in test reported as skipped is not a successful live run.
