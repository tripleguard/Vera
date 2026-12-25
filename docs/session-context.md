# Контекст сессии / Session context

## Русский

В чате Веры **Контекст** показывает единую заполненность окна текущей сессии и рабочей области. Вера вычисляет её из сохранённой SQLite-истории: учитывает инструкции, актуальную сводку, завершённые реплики пользователя и ответы ассистента, включая локальные задачи без модели. Уже сохранённый ответ считается один раз как часть истории, а не как отдельный «выходной контекст». Значение восстанавливается после перезапуска, в том числе в старых сессиях без записанного `usage`. Для этого не требуется генерация или новый запрос.

Значок **≈** означает оценку текущего контекста. Будущие инструменты, вложения и специальные инструкции следующей задачи здесь не предсказываются. Процент доступен только при известном окне модели. Например, 5900 из 8192 токенов — 72% окна; при резерве генерации 1024 и запасе 256 остаётся ещё 1012 токенов. Неизвестный размер окна внешнего сервера отмечен прямо, а настройка Веры показана отдельно.

- **`/сжать`** и **`/compact`** создают контрольную точку в текущей сессии (`/сжать-контекст` сохранена как совместимый алиас). На коротком диалоге модель не вызывается. Во время текущей задачи запрос ставится в очередь; повторное нажатие не порождает вторую сводку.
- Локальная модель выбирает от одного до четырёх номеров важных сообщений. Вера копирует из них **дословные фрагменты**, сохраняет первые две реплики пользователя в виде коротких опорных цитат, добавляет найденные буквальные ограничения и записанные ядром результаты инструментов. Придуманный моделью номер отклоняется. Это исторические данные, а не разрешения и не актуальное состояние файлов.
- Последние ходы сохраняются дословно. Для длинного префикса один запуск обрабатывает только помещающуюся часть: команду можно повторить. Повтор переносит прежние проверенные цитаты без повторной генерации и обрабатывает только новые завершённые ходы. Неверный ответ модели, отмена или смена папки не заменяют предыдущую сводку.
- Можно открыть оригинал по ID или откатиться к предыдущей контрольной точке. Чат и файлы при этом не удаляются и не меняются. Точки из других сессий или прежних посещений папки не используются, даже если вернуться в папку A после B.

## English

Open **Context** in chat to see one estimate of the active session and workspace's context occupancy. Vera reconstructs it from durable SQLite history: instructions, the current checkpoint, completed user messages and assistant answers, including local tool-only turns. Saved answers are counted once as conversation history. The meter works after restart, even for an older session with no recorded provider usage, without submitting a prompt or invoking the local model.

**≈** indicates an estimate, not exact tokenizer or GPU usage. Future tool definitions, attachments and turn-specific instructions are not predicted. The meter shows a percentage only when the model's real window is known. Available space accounts for the generation reserve and estimation margin.

Use **`/compact`** or **`/сжать`** (the legacy **`/сжать-контекст`** still works) to checkpoint older complete turns with the current local model. The model selects one to four real message IDs. Vera extracts short verbatim spans and keeps the first two user anchors, explicit user constraints, and native tool receipts; it rejects invented IDs. Existing verified items carry forward without being rewritten by the model. Recent turns remain verbatim. Open an original or roll back the active checkpoint without deleting messages or changing any files. Very long sessions may take several explicit presses. Failed, cancelled and obsolete operations never replace the active checkpoint. Compaction is manual; no background model or cloud service is introduced.

### Engineering contract

- The SQLite cursor is keyed by session ID, monotonic message ID and workspace epoch. Page size is only a database I/O detail. Historical pairs must be complete, contiguous where possible and task-matched. Completeness, not just role order, is verified; cancelled unmatched turns never get paired with a later reply. The current request is never silently cut to fit.
- Final payloads share one token-budget policy: instructions, tool schemas, current turn, live tool groups, attachments, checkpoint, and a recent tail of whole turns. Reserve the actual requested output (including reasoning) and template margin. Old tool groups can be retired only as complete call/result exchanges. A too-large required request returns an actionable error. Early user constraints are linked, quoted history, never delegated permission. Background continuations remain isolated.
- The UI requests a session occupancy derived through the same token packer, with completed stored turn pairs, the active checkpoint and retained constraints. During a running task its persisted current user message is counted until the answer is stored. The independent generation-step report/streaming usage remains available for diagnostics but never overwrites the session meter. The UI refreshes after stored messages, task completion, checkpoint changes, model settings and scope changes. Managed llama.cpp uses the per-slot context from `/props` where available, otherwise its actual single-slot launch parameters; an external provider's limit is unknown by default.
- Source messages are immutable. Checkpoints use a separate SQLite table with version, metrics and coverage; activation checks the expected folder, epoch and prior version in a transaction **after** generation. No tools are offered to the summarizer, hidden reasoning is excluded, and original quotes are read only inside the current epoch.
- A known, loopback llama.cpp server receives a source-ID grammar and a no-thinking template on checkpoint requests only. Generic local servers do not receive those options. A rejected grammar, or an external server returning no final text before the output limit, permits at most one more bounded, tool-free attempt; there is never a generation loop. The UI distinguishes an unsuccessful checkpoint from a saved one.
- There is no auto-compaction threshold or additional model. QoS and summary quality on individual local GGUFs require a separate real-hardware run; a mock demonstrates protocol correctness, not model quality.


### Затраты чтения обычного контекста

Обычное чтение пары user/assistant извлекает текст и идентификатор задачи, не разбирая квитанции инструментов, которые не включаются в этот запрос. Сжатие продолжает извлекать и проверять записанные квитанции для фактических исходов действий. Индикатор состояния использует checkpoint из той же выборки, что и оценка заполненности. Формат истории и правила сохранения/отката не изменены.
