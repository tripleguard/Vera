//! Only structured tool diagnostics are translated. Document contents, transcripts,
//! model tokens and arbitrary process output never pass through a global translator.
use std::borrow::Cow;
use crate::{Language, tools::ToolResult};

// Canonical managed-runtime diagnostics stay in the internal fallback language.
// Resolve only Vera-owned setup messages when publishing a localized status.
pub const GGUF_NOT_FOUND: &str = "Модель GGUF не найдена. Укажите model.path в config.json";
pub const GGUF_INVALID_PATH: &str = "В model.path должен быть путь к файлу весов GGUF";

pub(crate) fn model_setup_text(language: Language, diagnostic: &str) -> &str {
    if !language.is_en() {
        return diagnostic;
    }
    match diagnostic {
        GGUF_NOT_FOUND => "GGUF model not found. Set model.path in config.json to the path of your .gguf file.",
        GGUF_INVALID_PATH => "Set model.path in config.json to a GGUF model weights file, not a folder or a vision projector.",
        "Некорректное имя модели GGUF" => "The GGUF model filename is invalid.",
        "Не найден llama-server.exe. Установите локальный рантайм Vera" => "llama-server.exe was not found. Install Vera’s local runtime.",
        _ => diagnostic,
    }
}

pub(crate) fn tool_text<'a>(lang: Language, tool: &str, r: &'a ToolResult) -> Cow<'a,str> {
 let raw = r.message.as_str();
 if !lang.is_en() || !(r.error_code.is_some() || matches!(tool, "power" | "window" | "system_sound" | "system_brightness" | "recycle_bin" | "open_app" | "close_app" | "open_local_path" | "heartbeat" | "reminders" | "session_search" | "check_source")) { return Cow::Borrowed(raw); }
 if r.error_code == Some("search_limited") {
    return Cow::Owned(raw.replace("Слишком много запросов к поисковику.", "Too many search requests.")
        .replace("Поисковик временно ограничил доступ.", "Search access is temporarily restricted.")
        .replace("Повторите поиск через", "Try searching again in")
        .replace("мин.", "min.").replace("сек.", "sec."));
 }
 let simple = match raw {
    "Укажите задержку от 1 секунды до 24 часов." => "Choose a delay between one second and 24 hours.",
    "Некорректное имя приложения." => "The application name is invalid.",
    "У приложения нет проверенного локального пути." => "No verified local path was found for this application.",
    "Другое системное действие ещё выполняется." => "Another system action is still running.",
    "Действие отменено до отправки Windows." => "The action was cancelled before it reached Windows.",
    "Windows выполнила переход в спящий режим." => "Windows entered sleep mode.",
    "Windows не подтвердила переход в спящий режим." => "Windows did not confirm entering sleep mode.",
    "Некорректная команда питания." => "Invalid power command.",
    "Windows приняла команду выключения." => "Windows accepted the shutdown command.",
    "Windows приняла команду перезагрузки." => "Windows accepted the restart command.",
    "Windows отменила запланированное выключение или перезагрузку." => "Windows cancelled the scheduled shutdown or restart.",
    "Windows отклонила команду питания." => "Windows rejected the power command.",
    "Не удалось запустить системную команду питания." => "The Windows power command could not be started.",
    "Windows не подтвердила изменение громкости." => "Windows did not confirm the volume change.",
    "Укажите целое число от 0 до 100 процентов." => "Enter a whole number between 0 and 100 percent.",
    "Поддерживаемый экран для управления яркостью не найден." => "No supported display for brightness control was found.",
    "Найдено несколько экранов с управлением яркостью. Укажите нужный экран." => "Multiple brightness-capable displays were found. Choose the intended display.",
    "Windows не подтвердила изменение яркости." => "Windows did not confirm the brightness change.",
    "Экран не подтверждает нулевую яркость. Укажите уровень от 1 до 100 процентов." => "The display does not advertise zero brightness. Specify a level between 1 and 100 percent." ,
    "Для запуска этого алиаса требуется явно уточнить приложение и способ запуска." => "Specify the application and launch method for this alias.",
    "Не удалось однозначно проверить установленное приложение. Уточните точное имя." => "The installed application could not be verified uniquely. Specify its exact name.",
    "Найдено несколько подходящих приложений. Уточните точное имя." => "Multiple applications match. Specify the exact one.",
    "Команда отправлена активному проигрывателю." => "The command was sent to the active media player.",
    "Windows приняла запрос на открытие корзины." => "Windows accepted the request to open the Recycle Bin.",
    "Корзина очищена." => "The Recycle Bin was emptied.",
    "Windows не подтвердила очистку корзины." => "Windows did not confirm that the Recycle Bin was emptied.",
    "Windows не вернула состояние корзины." => "Windows did not return the Recycle Bin status.",
    "Windows приняла запрос на сворачивание активного окна." => "Windows accepted the request to minimize the active window.",
    "Windows не подтвердила сворачивание активного окна." => "Windows did not confirm that the active window was minimized.",
    "Путь приложения больше недоступен." => "The application path is no longer available.",
    "Путь приложения не указывает на файл." => "The application path does not point to a file.",
    "Windows приняла запрос на запуск приложения." => "Windows accepted the request to launch the application.",
    "Для управления окном нужен проверенный путь исполняемого файла приложения." => "A verified application executable is required to manage its window.",
    "Окно приложения не найдено." => "No application window was found.",
    "Окно приложения активировано." => "The application window was activated.",
    "Windows не подтвердила активацию окна приложения." => "Windows did not confirm that the application window was activated.",
    "Действие доступно в Windows." => "This action requires Windows.",
    "Укажите полный локальный путь к объекту." => "Enter the full local path.",
    "Из чата можно открыть папку, текстовый файл, документ или изображение." => "Chat can open folders, text files, documents and images.",
    "Открытие отменено." => "Opening was cancelled.",
    "Локальный объект нужного типа недоступен или находится за перенаправлением." => "The requested local file or folder is unavailable or points somewhere else.",
    "Не удалось обратиться к оболочке Windows." => "The Windows shell could not be reached.",
    "Требуется оболочка Windows." => "The Windows shell is required.",
    "Укажите время в формате ЧЧ:ММ или положительную длительность." => "Enter a time in HH:MM format or a positive duration.",
    "Достигнут лимит напоминаний или длины текста." => "The reminder count or text length limit was reached.",
    "Изменение расписания отменено." => "The schedule change was cancelled.",
    "Не удалось прочитать или сохранить расписание напоминаний." => "Couldn’t read or save the reminder schedule.",
    "Укажите действительное время или интервал." => "Enter a valid time or repeat interval.",
    "Такая проверка уже включена." => "This check is already enabled.",
    "Достигнут лимит периодических задач." => "The scheduled task limit was reached.",
    "Не удалось прочитать или сохранить периодические задачи." => "Couldn’t read or save scheduled tasks.",
    "Совпадений нет." => "No matches.",
    "Синтаксис Python корректен." => "Python syntax is valid.",
    "Выберите папку проекта с исходным файлом." => "Choose the project folder containing the source file.",
    "Укажите Python-файл в выбранной папке проекта." => "Select a Python file inside the workspace.",
    "Не удалось открыть выбранный Python-файл." => "Couldn’t open the selected Python file.",
    "Поддерживается непустой Python-файл размером до 64 КиБ." => "Select a nonempty Python file no larger than 64 KiB.",
    "Локальный интерпретатор Python недоступен." => "The local Python interpreter is unavailable.",
    "Запуск интерпретатора отменён." => "Starting the interpreter was cancelled.",
    "Файл документа недоступен." => "The document is unavailable.",
    "Укажите полный локальный путь к документу." => "Enter the full local path to the document.",
 _ => "" };
 if !simple.is_empty() { return Cow::Borrowed(simple); }
 // Interpolations below are bounded to the originating tool; user data is copied intact.
 let patterns: &[(&str,&str,&str,&str)] = match tool {
 "system_sound" => &[("Громкость установлена на ","%.","Volume set to ","%.")],
 "system_brightness" => &[("Яркость установлена на ","%.","Brightness set to ","%."),("Windows сообщила фактическую яркость ","%.","Windows reported the actual brightness as ","%.")],
 "power" => &[("Выключение запланировано через "," с.","Shutdown scheduled in "," s."),("Перезагрузка запланирована через "," с.","Restart scheduled in "," s.")],
 "window" => &[("Команда передана окнам: ",".","Windows received the command for "," windows.")],
 "recycle_bin" => &[("В корзине "," объектов.","Items in the Recycle Bin: ","."),("Запрос закрытия передан окнам корзины: ",".","Recycle Bin windows asked to close: ",".")],
 "open_app" => &[("Приложение «","» не найдено.","Application “","” was not found.")],
 "close_app" => &[("Запрос закрытия передан окнам приложения: ",".","Application windows asked to close: ","."),("Приложение «","» не найдено.","Application “","” was not found.")],
 "open_local_path" => &[("Windows приняла запрос на открытие «","».","Windows accepted the request to open “","”.")],
 "heartbeat" => &[("Периодическая задача добавлена: «","».","Scheduled task added: “","”."),("Удалено периодических задач: ",".","Scheduled tasks removed: ","."),("Периодических задач: ","","Scheduled tasks: ","")],
 _ => &[] };
 for &(prefix,suffix,before,after) in patterns { if let Some(value) = raw.strip_prefix(prefix).and_then(|v|v.strip_suffix(suffix)) {return Cow::Owned(format!("{before}{value}{after}"));} }
 if cfg!(feature="web-fixtures") && raw.starts_with("Стенд Windows подтвердил ") { return Cow::Owned(raw.replacen("Стенд Windows подтвердил ", "Windows fixture confirmed ", 1)); }
 Cow::Borrowed(raw)
}
