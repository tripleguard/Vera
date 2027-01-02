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

// Keep the canonical internal browser receipts as data for preview and plan
// checks. Translate only Vera-owned status messages at the display boundary;
// the page evidence, URLs, titles, output and native error details stay opaque.
fn browser_status(r: &ToolResult) -> Option<&'static str> {
    let code = r.error_code;
    if r.outcome == "ok" && code.is_none() && r.message == "Состояние вкладки подтверждено." {
        return Some("Tab state verified.");
    }
    if r.outcome == "ok" { return None; }
    Some(match (code, r.message.as_str()) {
        (Some(c), "Операция браузера не подтверждена.") if c.starts_with("browser_") => "Browser action could not be verified.",
        (Some("browser_load_failed"), "Не удалось загрузить страницу.") => "Could not load the page.",
        (Some("browser_loading"), "Читаемый документ пока не подтверждён.") => "A readable document has not been verified yet.",
        (Some("browser_incomplete_snapshot"), "WebView не подтвердил читаемый документ и его публичный адрес.") => "WebView could not verify a readable document and its public URL.",
        (Some("browser_no_progress"), "Вкладка уже выбрана или достигнут край страницы.") => "The tab is already selected or the end of the page has been reached.",
        (Some("browser_no_progress"), "Остановился, чтобы не повторять тот же шаг без результата.") => "Stopped rather than repeat a step without progress.",
        (Some("browser_tab_limit"), "Все вкладки заняты.") => "All browser tabs are in use.",
        (Some("browser_no_tab"), "В этом чате нет открытой вкладки Vera.") => "No Vera tab is open in this chat.",
        (Some("browser_stale_reference"), "Элемент изменился до выполнения действия.") => "The element changed before the action.",
        (Some("browser_stale_document"), "Открытый документ изменился.") => "The open document changed.",
        (Some("browser_stale_document"), "Вкладка или документ изменились. Я не продолжал в другой вкладке или на другой странице.") => "The bound tab or document did not match. I did not continue on a different tab or page.",
        (Some("browser_stale_element"), "Прочитайте открытую вкладку заново, чтобы обновить ссылки на элементы.") => "Read the open tab again to refresh the element references.",
        (Some("browser_use_fill"), "Для поля поиска укажите текст и ссылку на элемент.") => "Specify the search text and element reference.",
        (Some("browser_needs_user"), "Продолжите действие вручную во вкладке Vera.") => "Continue the action manually in the Vera tab.",
        (Some("browser_unavailable"), "Вкладка Vera недоступна.") => "The Vera tab is unavailable.",
        (Some("browser_unavailable"), "Откройте окно чата Vera.") => "Open the Vera chat window.",
        (Some("browser_busy"), "Встроенный браузер занят.") => "The built-in browser is busy.",
        (Some("browser_unconfirmed"), "Браузер не подтвердил результат операции.") => "The browser did not confirm the action result.",
        (Some("browser_bad_reply"), "Браузер вернул неизвестное состояние.") => "The browser returned an unknown state.",
        (Some("browser_bad_reply"), "Браузер не подтвердил вкладку.") => "The browser did not confirm the tab.",
        (Some("browser_disconnected"), "Связь с окном браузера потеряна. Проверьте состояние вкладки.") => "Connection to the browser window was lost. Check the tab state.",
        (Some("browser_timeout"), "Браузер не ответил вовремя. Проверьте состояние вкладки.") => "The browser did not respond in time. Check the tab state.",
        _ => return None,
    })
}

pub(crate) fn tool_text<'a>(lang: Language, tool: &str, r: &'a ToolResult) -> Cow<'a,str> {
 let raw = r.message.as_str();
 if lang.is_en() && matches!(tool, "browser" | "browser_read" | "preview_site" | "preview_click") {
    if let Some(text) = browser_status(r) { return Cow::Borrowed(text); }
 }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::browser::{Reply, Snapshot};
    use serde_json::json;

    #[test]
    fn workflow_display_localizes_status_but_not_page_evidence() {
        let marker = "Состояние вкладки подтверждено.";
        let reply: Reply = serde_json::from_value(json!({
            "code":"ok","tabId":"browser-0000000000000000","document":3,
            "url":"https://example.test/","title":marker,
            "text":marker,"facts":marker
        })).unwrap();
        let r = reply.workflow_result();
        assert_eq!(tool_text(Language::Ru, "browser", &r), marker);
        assert_eq!(tool_text(Language::En, "browser", &r), "Tab state verified.");
        assert_eq!(tool_text(Language::En, "shell", &r), marker);
        let snap: Snapshot = serde_json::from_str(r.detail.as_deref().unwrap()).unwrap();
        assert_eq!(snap.text, marker);
        assert_eq!(snap.title, marker);
        assert_eq!(snap.facts, marker);
        assert!(!tool_text(Language::En, "browser", &r).contains("example.test"));
        let stdout = ToolResult::ok(format!("exit=0\n{marker}"));
        assert_eq!(tool_text(Language::En, "shell", &stdout), stdout.message.as_str());
        // Direct observations can contain any page text, including these phrases.
        let direct = ToolResult::ok(format!("Снимок страницы (browser-0000000000000000)\nСодержимое страницы: {marker}"));
        assert_eq!(tool_text(Language::En, "browser_read", &direct), direct.message.as_str());
    }

    #[test]
    fn only_known_browser_status_and_matching_code_are_translated() {
        for (code, ru, en) in [
            ("browser_loading", "Читаемый документ пока не подтверждён.", "A readable document has not been verified yet."),
            ("browser_stale_reference", "Элемент изменился до выполнения действия.", "The element changed before the action."),
            ("browser_no_progress", "Остановился, чтобы не повторять тот же шаг без результата.", "Stopped rather than repeat a step without progress."),
            ("browser_unconfirmed", "Операция браузера не подтверждена.", "Browser action could not be verified."),
            ("browser_needs_user", "Продолжите действие вручную во вкладке Vera.", "Continue the action manually in the Vera tab."),
            ("browser_busy", "Встроенный браузер занят.", "The built-in browser is busy."),
            ("browser_timeout", "Браузер не ответил вовремя. Проверьте состояние вкладки.", "The browser did not respond in time. Check the tab state."),
        ] {
            let r = ToolResult::error(code, ru);
            assert_eq!(tool_text(Language::En, "browser", &r), en);
            assert_eq!(tool_text(Language::Ru, "browser", &r), ru);
            assert_eq!(tool_text(Language::En, "shell", &r), ru);
            assert_eq!(tool_text(Language::En, "browser", &ToolResult::error("other", ru)), ru);
        }
    }
}
