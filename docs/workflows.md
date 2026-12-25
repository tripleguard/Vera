# Vera workspace recipes / Примеры работы с Верой

[English](#english) · [Русский](#русский) · [README](../README.md)

## English

### Continue a conversation

The **Context** indicator estimates how much of the model’s window the active session and workspace use. It returns when you reopen Vera. Type `/compact` in the chat to give older turns a shorter checkpoint while keeping recent turns verbatim. It does not erase the transcript, change files or start a new session.

To replace a request rather than summarize it, choose **Edit** beside your message. Its text returns to the composer and subsequent turns leave the active context. Vera also rewinds text edits recorded by its workspace writer. **Cancel** brings the original conversation and those files back until you send a replacement. A conflicting manual edit blocks the rewind rather than being overwritten. Shell commands, external actions, separately saved facts and binary files (including Office documents) do not roll back. [Context](session-context.md#english) · [Editing and undo](session-rewind.md#english)

### Find a file, inspect it, then edit

1. Choose a workspace in the right panel. The first row, `../`, goes up one level; above the drive root it lists drives.
2. Ask **“Find the file Budget.xlsx.”** A plain filename lookup does not need the language model. Vera ranks exact names and extensions ahead of transliterations and small typos. It searches names, not document contents. With a workspace selected, it stays inside it; otherwise it uses configured or default locations. A partial result is not proof the file does not exist. During an actual name lookup, Mini-Vera displays her magnifying-glass animation, even if the answer is ready almost immediately. Opening a known folder does not trigger it.
3. Double-click `Budget.xlsx` or open its attachment in chat. Switch sheets or page through the rows. A `.docx` preview shows paragraphs, headings and tables. Both are read-only; old `.xls`/`.doc` files must first be converted. Pictures, charts and Word page layout are not reproduced here.
4. To change the workbook, **ask in chat**: “In Budget.xlsx, change B2 on the Plan sheet to 24 and append the row March, 18.” You can also create a workbook with multiple sheets. Numbers can stay numeric, while identifiers such as `007` can stay text. Request a simple same-sheet formula explicitly; Vera writes it but does not calculate it. Unsupported edits fail without saving part of the change. Books with macros or external links and sheets with complex structures are not suitable for editing in Vera; keep the original and use Excel for these.

For a **presentation**, give the intended audience, a point to make and any real figures. For example: “Create a PPTX comparing two response times, 120 ms and 85 ms; include the project image images/prototype.png.” Layout follows the content; comparable labelled numbers can become an editable chart. An illustration must be a named local PNG or JPEG, not an image that Vera is expected to download. [Office details](desktop-rust.md) · [File search](rust-discovery.md) · [Presentation generator](rust-tools.md)

### Schedule a delivery, not just a reminder

- For news, ask **“Every morning give me an IT news roundup.”** If you leave out the time, Vera asks before saving the daily schedule. She filters public feeds by topic and publication date (last 72 hours); each item links to the publisher. Previously shown links or normalized titles are skipped. Unavailable feeds or no fresh matches may mean no stories.
- For a document, open **Scheduled tasks**, choose **Run a task** instead of **Reminder**, set the time and describe the result: “Research the Hubble telescope online and prepare a DOCX with source links.” Open the task’s chat for its result and, on success, its file. A comparison missing the required source evidence may fail without an attachment; a schedule does not guarantee that the internet or the model will supply an answer.
- Daily actions such as launching an app use local time. If Vera was closed when an action was due, choose whether to run it now or skip it. Missed days do not produce a backlog of launches.

### Check what happened

**“Open terminal”** opens the built-in CMD; it does not authorize the agent to execute a PowerShell command. In the logs you can copy the final answer, tool calls and results. A separate reasoning entry appears only if the local model returns one. Before sharing a log, check for your prompts, file paths and document excerpts.

**“What time is it?”** reads the device clock without a model or web request. **“When was it released?”** is a different question: after you name a public product, Vera can carry its name into a web search without sending the full chat. Check the linked source for the specific edition or version. To speed up repeat model loads, Vera can reuse successful GPU placement for a compatible setup when there is enough free memory; otherwise llama.cpp determines it again. Local memory lookup, history reading and the selection of web passages also avoid repeated work. These changes do not guarantee a higher token generation rate. [Managed model loading](rust-model-storage.md)

## Русский

### Продолжить разговор

Индикатор **Контекст** оценивает, сколько места в окне модели занимает активная сессия с выбранной рабочей папкой. Он восстанавливается после перезапуска Веры. Введите `/сжать`: вместо части старых реплик модель получит краткую сводку, а последние ходы останутся дословными. Переписка не удалится, файлы не изменятся, новая сессия не создаётся.

Чтобы **заменить** просьбу, а не сжать историю, нажмите кнопку редактирования рядом со своим сообщением. Текст вернётся в поле ввода, последующие ходы уйдут из активного контекста. Вера также откатит правки текста, которые записал её инструмент работы с проектом. До отправки замены кнопка **Отменить** вернёт исходный диалог и эти файлы. Если файл с тех пор исправили вручную, Вера остановит откат, а не затрёт изменения. Команды терминала, внешние действия, отдельно сохранённые факты и бинарные файлы (в том числе документы Office) не откатываются. [Контекст](session-context.md#русский) · [Редактирование и отмена](session-rewind.md#русский)

### Найти файл, проверить и изменить

1. Выберите рабочую папку в правой панели. Первая строка `../` поднимает на уровень выше, а из корня диска открывает список дисков.
2. Попросите: **«Найди файл Бюджет.xlsx»**. Для простого поиска по имени не нужна языковая модель. Точное имя и расширение приоритетнее совпадений по транслиту или с небольшой опечаткой. Поиск проверяет имена, а не содержимое. При выбранной рабочей папке Вера ищет только в ней; без неё использует настроенные или стандартные каталоги. Частичный результат не означает, что файла нет. При настоящем поиске по имени мини-Вера достаёт лупу, даже если результат готов почти сразу. Обычное открытие папки не запускает эту анимацию.
3. Дважды щёлкните по `Бюджет.xlsx` или откройте вложение в чате. Можно переключать листы и листать строки. У `.docx` в предпросмотре видны абзацы, заголовки и таблицы. Оба формата открываются только для чтения; старые `.xls`/`.doc` сначала нужно конвертировать. Иллюстрации, диаграммы и точная вёрстка здесь не отображаются.
4. Для правки **напишите в чат**: «В Бюджет.xlsx замени B2 на листе План на 24 и добавь в конец строку Март, 18». Можно создать новую книгу сразу с несколькими листами. Числа могут оставаться числами, а коды вроде `007` — текстом. Если нужна простая формула по ячейкам одного листа, попросите о ней явно. Вера запишет её, но не будет вычислять. Неподдерживаемая правка не запишется частично. Книги с макросами или внешними ссылками и листы со сложной структурой лучше редактировать в Excel, сохранив оригинал.

Для **презентации** укажите, кому она адресована, что хотите показать и какими числами это подкрепить. Например: «Сделай PPTX, сравни время ответа 120 мс и 85 мс, добавь иллюстрацию из images/prototype.png». Композиция слайдов зависит от материала; сравнимые подписанные числа позволяют сделать редактируемую диаграмму. Для иллюстрации укажите путь к местному PNG или JPEG: сам генератор картинки из сети не скачивает. [Работа с Office](desktop-rust.md) · [Поиск файлов](rust-discovery.md) · [Генерация презентаций](rust-tools.md)

### Получить результат по расписанию

- Для новостей попросите: **«Каждое утро присылай сводку ИТ-новостей»**. Если не назвать время, Вера спросит его до сохранения ежедневного расписания. Она отбирает публикации из открытых лент по теме и дате (не старше 72 часов) и прикладывает ссылку на издателя. Уже показанные ссылки или нормализованные заголовки пропускаются. Если ленты недоступны или свежих совпадений нет, сводка может оказаться пустой.
- Для документа откройте **Регулярные задачи**, выберите **Выполнить задачу**, а не **Напоминание**, задайте время и опишите результат: «Найди в интернете информацию о телескопе Хаббл и подготовь DOCX со ссылками на источники». Итог и, при успешном выполнении, файл появятся в чате задачи. Если для сравнения не удалось подтвердить нужные сведения источниками, Вера может завершить задачу без вложения. Само расписание не гарантирует доступность сети или качество ответа модели.
- Ежедневные действия, например запуск приложения, привязаны к местному времени. Если Вера была закрыта в назначенный час, она предложит выполнить пропущенное действие или пропустить его. За несколько пропущенных дней приложение не запустится несколько раз подряд.

### Проверить, что произошло

**«Открой терминал»** открывает встроенный CMD, но не даёт разрешения выполнить команду в PowerShell агента. Из логов можно скопировать итоговый ответ, вызовы инструментов и результаты. Отдельная запись с рассуждением появляется только тогда, когда его вернула локальная модель. Перед отправкой лога проверьте, нет ли в нём ваших сообщений, путей или фрагментов документов.

**«Который час?»** возвращает время с системных часов без обращения к модели и сети. **«А когда она вышла?»** — другой случай: если вы только что назвали публичный продукт, Вера может подставить его название в веб-поиск, не отправляя всю переписку. Нужную редакцию или версию стоит сверить по ссылке на источник. При повторном запуске модели Вера может использовать запомненное распределение слоёв на GPU, если настройки совместимы и памяти достаточно; иначе llama.cpp подберёт его заново. Поиск в памяти, чтение истории и выбор выдержек из веб-страниц также не повторяют лишнюю работу. Это не обещание более высокой скорости генерации токенов. [Как подбирается размещение модели](rust-model-storage.md)
