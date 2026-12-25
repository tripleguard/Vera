# Редактирование и отмена / Editing and undo

## Русский

Нажмите кнопку редактирования рядом со своим сообщением. Вера сразу перенесёт его текст и доступное вложение в поле ввода. Само сообщение и все последующие убираются из текущего диалога, а связанные отслеживаемые изменения файлов возвращаются в прежнее состояние. До отправки новый текст не увидит модель.

Маленькая кнопка **Отменить** рядом с полем ввода возвращает исходную переписку, контрольную точку контекста, план задачи и состояние отслеживаемых файлов. Она доступна и после повторного открытия сессии, пока вы не отправили новый обычный текст. После отправки исходная ветка остаётся в локальном архиве, но больше не используется как активная история. Сжатие контекста или смена настроек не подтверждают редактирование.

Вера отменяет только проверенные текстовые изменения, записанные её инструментом `project_write` в той же рабочей папке. Если файл изменил пользователь или другая сессия либо снимок отсутствует, операция блокируется целиком: Вера не удаляет сообщения и не перезаписывает файлы. Если файл изменился уже после редактирования, кнопка «Отменить» также не перезапишет его. Вернитесь в исходную рабочую папку для отправки нового текста или завершите отмену. Внешние действия, команды, процессы, автоматизации, отдельно сохранённая память, каталоги и бинарные файлы не воспроизводятся и не отменяются автоматически; Вера кратко предупреждает о них.

## English

Choose **Edit** beside your own message. Vera immediately stages its original text and available attachment in the composer, removes the selected message and its descendants from the active conversation, and reverses the associated tracked text-file changes.

The small **Cancel** button beside the composer restores the exact original conversation, context checkpoint, task plan and tracked file contents. Undo survives reopening the session and remains available until a replacement ordinary message is sent. Sending completes the edit; the old branch remains in the local archive but is no longer active context. Context compression and settings changes do not confirm an edit.

Vera reverts only verified text edits made by its native `project_write` tool in the same workspace. If a file changed manually, another session changed it, or a required snapshot is missing, the operation is blocked in its entirety. Undo likewise refuses to overwrite anything edited after the rewind. Return to the original workspace to send the replacement or undo the edit. Untracked shell commands, online actions, running processes, schedules, separately saved memories, directories and binary changes are not replayed or undone; Vera displays a short warning.

### Implementation limits

Snapshots are local and scoped to the real folder identity. The tracked text writer accepts UTF-8 files of up to 256 KiB. Snapshot payloads have a 64 MiB retention budget; expired entries are marked unavailable. An operation is limited to 128 distinct paths and 16 MiB of snapshot revisions. Durable journals and non-replacing file moves support recovery if Vera closes mid-operation. This is not a Git reset or a general OS undo.


### Измерение отзывчивости

Файловый откат пока выполняется под общей блокировкой ядра. Это намеренно сохраняет согласованность журнала и сессии, но при тяжёлой операции может задержать Stop даже в независимом рабочем пространстве. Для диагностики в отдельном тестовом процессе можно задать `VERA_PERF_TRACE=1`: `rewind_mutex_wait_us`, `rewind_mutex_hold_us`, `stop_mutex_wait_us`, `stop_mutex_hold_us` отмечают длительности в микросекундах через поле `n`. Идентификаторы сессий, пути, содержимое и команды не пишутся. Эти события отправляются после освобождения mutex. Тестовые замеры не выполняют откат пользовательских файлов. Выделение отдельного рабочего потока для отката требует эквивалентной резервации сессии, пересекающихся каталогов и ревизий файлов, а не простого отпускания блокировки.
