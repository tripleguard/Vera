# Настройки Vera

[English overview](#english)

Настройки открываются отдельным компактным диалогом поверх чата с восемью разделами.
В группе «Приложение» находятся оформление, цветовая схема, чат, общие и «О программе»;
в группе «Агент» — модель, голос и память.
Панель навигации и область параметров имеют отдельные места в диалоге.
Кнопка в верхнем правом углу разворачивает диалог почти на весь чат или
возвращает компактный размер. В узком окне навигация заменяется списком разделов.
Escape и крестик закрывают настройки с проверкой ожидающих правок.
Данные памяти и модуль карты загружаются при входе в раздел. При ошибке карты открывается список.
Ctrl+K переводит фокус в поиск настроек. Выбор результата открывает
нужный параметр и раскрывает вложенную группу. Используются единые переключатели,
собственные цветовые схемы Vera и доступные выпадающие списки. Расписание
открывается отдельно из левого меню.

Изменения применяются автоматически после короткой паузы; числовые и
текстовые поля проверяются при завершении ввода. Очередь сохраняет
последние правки даже при медленном ответе ядра. При ошибке есть
сообщение и повторная попытка. Закрытие настроек сохраняет корректные
ожидающие правки, а для несохранённых или недопустимых значений требует
подтверждения. Нет общей кнопки «Сохранить» и постоянной нижней панели.
Настройка, требующая перезапуска, сохраняется отдельно до явного нажатия
«Перезапустить» без второго системного диалога. Системные инструкции применяются отдельной кнопкой.

Исходным референсом для группировки параметров служил Hermes Desktop; текущая компоновка Vera использует собственный компактный диалог.

- [Settings entry / navigation, search](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/settings/index.tsx)
- [Overview and breadcrumb redesign](https://github.com/NousResearch/hermes-agent/pull/164762)
- [Section cards and alignment](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/redesign/page-section.css)
- [Settings rows](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/settings/global-overviews.css)
- [Appearance settings](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/settings/appearance-overview.tsx)
- [Voice sections](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/settings/voice-desktop-rows.tsx)
- [Autosave behavior](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/app/settings/config-settings.tsx#L627-L743)

## Реальные параметры Vera

| Раздел | Возможности | Хранение |
|---|---|---|
| Оформление | Шрифт и язык интерфейса | Локальные настройки WebView и язык профиля |
| Цветовая схема | Поиск и предпросмотр 60 светлых и тёмных тем | Локальный и нативный выбор темы |
| Чат | Размер сообщений, плотность и автоматическое открытие журнала при старте | Локальные настройки WebView; применяются сразу |
| Общие | Мини-Вера и её автономность | Нативные настройки |
| О программе | Версия, ручная проверка релиза, ссылки проекта, движок модели | Версия сборки; проверка по запросу |
| Модель | Контекст, режим ресурсов, OCR, GPU/CPU, потоки генерации и обработки контекста, температура, top-p, max_tokens, top-k, min-p, repeat_penalty, системный промпт | Существующий ModelSettings / профиль |
| Голос | Микрофон, распознавание, устройство вывода, режим озвучивания, громкость, скорость, качество и штатные голоса | Существующие VoicePreferences / профиль |
| Память | Карта, профиль и факты | Существующая память |

Размер текста чата и плотность не масштабируют окно или виджет. Отдельная настройка
шрифта интерфейса позволяет выбрать встроенный Inter, системный шрифт Windows
(Segoe UI), Arial, Tahoma, Verdana или Calibri. Выбор сохраняется между запусками;
при отсутствии системной гарнитуры используются локальные резервные шрифты.
Текст кода и терминала остаётся моноширинным. Цветовая схема содержит ровно 30
светлых и 30 тёмных палитр. Фильтр ищет по русскому или английскому имени
в выбранной группе, а образцы позволяют оценить цвет без загрузки из сети.
Журнал можно открывать и закрывать в любой момент.
Параметры top-k/min-p/repeat_penalty доступны для управляемого llama.cpp,
а CPU threads применяются после перезапуска. Существующее подключение
локального LLM-сервера сохранено. Тип сохранённой периодической задачи нельзя изменить через существующий контракт расписания; чтобы изменить тип, создайте новую задачу. Новые облачные провайдеры, API-ключи,
подписки, сторонние шлюзы, неподдерживаемые MCP/approval режимы или
внешние хранилища не добавлены. В исходниках Hermes существуют и эти
разделы, но перенос интерфейса без реальной поддержки был бы вводящим
в заблуждение.

## Версия и обновления

В «О программе» отображается фактическая версия Vera, которую можно скопировать.
Кнопка «Проверить» вручную обращается к официальному GitHub Releases. Если сборка
новее опубликованного релиза, это отображается отдельно. Приложение при этой
проверке не скачивается и не устанавливается. Доступны ссылки на описание релиза,
руководство, GitHub Issues, сайт и исходники. В «Дополнительно» отдельно
проверяется и обновляется движок llama.cpp; действуют прежние подтверждения
установки и перезапуска. [Управляемый llama.cpp](rust-model-storage.md#обновление-и-откат-версии-llamacpp)

## Проверки

`npm --prefix ui run test:renderer` включает
`ui/tests/settings-workspace.smoke.cjs`, `ui/tests/color-schemes.smoke.cjs` и `ui/tests/about-settings.smoke.cjs`. Отдельные тесты шрифтов находятся в `ui/tests/interface-font.smoke.cjs`. Тесты используют изолированные
профили и реальный WebView2. Один тест использует подставные данные агента, второй проверяет фактическое изменение config.json и heartbeat_tasks.json через нативный Rust IPC. Проверяются
переходы по разделам, поиск, сохранение настроек через существующий IPC,
локальные предпочтения после перезагрузки, светлая и тёмная темы и узкий
экран. Проверяются редакторы со валидацией, очередь сохранения, закрытие с
ожидающими правками, создание новой задачи и предупреждение о перезапуске. Для получения диагностических скриншотов в тестовом каталоге
установите `VERA_SETTINGS_PREVIEW=1` и `VERA_KEEP_SMOKE=1`.

## Регулярные задачи

Расписание открывается из левого меню и загружается отдельно от настроек.
В боковом редакторе можно начать с пустой формы или одного из десяти шаблонов.
Все десять шаблонов задают действия. Напоминание без выполнения выбирается отдельно.
Шаблон заполняет поля и не запускает действие. Кнопка «Создать задачу»
включает расписание, «Сохранить на паузе» оставляет его выключенным.
Правки существующей задачи применяются по кнопке «Сохранить».
Поле name необязательно и ограничено 100 символами. Для старых записей
без названия отображается инструкция. Расписание использует локальное
время компьютера и существующий планировщик работающей Веры.

После успешного выполнения действия кнопка «Открыть чат» ведёт в отдельный
диалог задачи. Существующие напоминания остаются напоминаниями. Старые
действия без явного выбора агентного режима сохраняют прежнюю обработку
до изменения инструкции. Для служебных команд с / расписание недоступно.

## English

Settings open in a compact dialog over the chat, not a separate Windows process.
The search field (Ctrl+K) takes you directly to matching controls. Use the expand
button at the top to give settings more room, or close the dialog to return to chat.
Most preferences save automatically; actions requiring a restart remain explicit.

- **Appearance:** interface language and font (bundled Inter, Windows system font, Arial, Tahoma, Verdana or Calibri).
- **Color scheme:** 30 light and 30 dark palettes with searchable previews; no online fonts or palettes.
- **Chat:** message text size, density and logs.
- **General:** Mini Vera and her autonomous activities.
- **About:** copy the actual app version, check the latest public GitHub release manually and access release notes, documentation and support. This check does not download the app. Manage the separate llama.cpp runtime under **More information**.
- **Model:** context, local model connection, GPU/CPU, generation and system prompt.
- **Voice:** input/output devices, wake name, reply mode and synthesis settings.
- **Memory:** profile, remembered facts and memory graph.

Scheduled tasks are available separately in the left sidebar.
See [model setup](rust-model-storage.md), [voice setup](rust-voice.md),
and the [README](../README.md#english) for the distinction between current
source and the published Windows release.
