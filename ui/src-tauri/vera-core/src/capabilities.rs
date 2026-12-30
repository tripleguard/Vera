use crate::{Kernel, StreamError, Tool, ToolResult, TurnInput};
use serde_json::Value;

impl Kernel {
    pub(crate) async fn lookup(
        &self,
        tool: Tool,
        args: &Value,
        input: &TurnInput,
        batch: &mut crate::memory::SearchBatch,
    ) -> Result<ToolResult, StreamError> {
        let Some(query) = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| {
                (1..=160).contains(&s.chars().count())
                    && args.as_object().is_some_and(|o| o.len() == 1)
            })
        else {
            return Ok(ToolResult::error(
                "invalid_arguments",
                "Укажите короткую тему поиска.",
            ));
        };
        if tool == Tool::Catalog {
            let q = query.to_lowercase();
            let matches: Vec<_> = self
                .capabilities()
                .filter(|c| c.keys.iter().any(|key| q.contains(key)))
                .map(|c| c.usage)
                .collect();
            let details = if matches.is_empty() {
                self.capabilities()
                    .map(|c| c.usage)
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                matches.join("\n")
            };
            return Ok(ToolResult::ok(details));
        }
        let query = query.to_string();
        let memory = self.memory.clone();
        let profile = self.profile_dir.clone();
        let session = input.session_id.clone();
        let stop = input.stop.clone();
        let mut reads = std::mem::take(batch);
        let (text, reads) = tokio::task::spawn_blocking(move || (match tool {
            Tool::Sessions => {
                crate::episodes::search(&profile, &session, &query, stop).map_err(|_| ())
            }
            Tool::Memory => Ok(memory.search_batch(&query, &mut reads).unwrap_or_default()),
            _ => Err(()),
        }, reads))
        .await
        .map_err(|_| StreamError::ToolWorker)?;
        *batch = reads;
        Ok(match text {
            Err(()) => ToolResult::error("lookup_failed", "Не удалось прочитать историю."),
            Ok(text) if text.is_empty() => ToolResult::ok("Совпадений нет.".into()),
            Ok(text) => ToolResult::ok(text),
        })
    }
}

// Keep discovery and the runtime prompt in sync. Descriptions never grant authority.
struct Capability {
    name: &'static str,
    keys: &'static [&'static str],
    usage: &'static str,
}
impl Kernel {
    fn capabilities(&self) -> impl Iterator<Item = Capability> {
        let browser = self.browser.attached();
        let code = self.code_runtime.get().is_some();
        [
            Some(Capability{name:"фоновые задачи и контроль CPU",keys:&["фон","процессор","cpu","мониторинг","сборк","расписан"],usage:"Проверяю доступность сайта и загрузку процессора по интервалу. Показываю фоновые задачи и результат. После подтверждённой фоновой сборки сообщаю итог."}),
            Some(Capability{name:"поиск в интернете и погода",keys:&["поиск","веб","интернет","погод","web"],usage:"Веб-поиск по команде «Найди в интернете …», чтение URL, погода по городу."}),
            Some(Capability{name:"поиск и чтение локальных файлов, документы и OCR",keys:&["файл","документ","ocr","file","текст"],usage:"Найди файл по имени или прочитай файл по указанному пользователем пути. Можно создать документ по явной просьбе."}),
            Some(Capability{name:"запуск приложений и системные команды",keys:&["запуск","систем","прилож","программ"],usage:"Открытие приложения по имени, абсолютная громкость и яркость поддерживаемого экрана. Уточни неоднозначную цель."}),
            Some(Capability{name:"вычисления, таймеры и напоминания",keys:&["таймер","врем","напомин","счита","вычисл"],usage:"Числовые выражения, установка и отмена таймеров, напоминания по времени."}),
            Some(Capability{name:"память (запомни, обнови, забудь), поиск по прошлым чатам",keys:&["памят","чат","истори","запом","memory"],usage:"Запомни: факт. Обнови факт: старый текст на новый текст. Забудь про факт. Найди в прошлых чатах тему."}),
            browser.then_some(Capability{name:"встроенный браузер Vera (открыть сайт, прочитать свою вкладку, нажать элемент, заполнить поле). Чужие вкладки не видны",keys:&["вклад","брауз","страниц","сайт","browser"],usage:"Открой URL во встроенном браузере. Прочитай текущую вкладку. Для нажатия и ввода нужен идентификатор элемента свежего снимка."}),
            Some(Capability{name:"Разработка в проекте",keys:&["код","программ","разработ","сайт","проект","powershell"],usage:"В выбранной папке создаю каталоги и файлы, правлю код. По просьбе запускаю команды с подтверждением и проверяю статический сайт."}),
            Some(Capability{name:"Команды в выбранной папке проекта",keys:&["bash","баш","терминал","папк","проект"],usage:"Выберите рабочую папку. Чтение через shell автоматически, остальные команды по явной просьбе с подтверждением."}),
            code.then_some(Capability{name:"выполнение кода по явной команде",keys:&["код","python"],usage:"Для выполнения кода требуется явная команда запустить код. Написание кода само по себе этого не разрешает."})
        ].into_iter().flatten()
    }

    pub(crate) fn catalog(&self) -> String {
        let operations: Vec<_> = self.capabilities().map(|c| c.name).collect();
        format!("Ты агент настольного приложения Vera. Возможности приложения: {}. Часть команд выполняет само приложение. На вопросы о возможностях отвечай по этому списку. Вызывай только переданные функции. Результаты используй для завершения исходной задачи.",operations.join("; "))
    }
}
