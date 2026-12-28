use crate::tools::{local_path, words_outside_quotes};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    General,
    Workspace,
    Execute,
    Author,
    Browser,
    Documents,
    Presentations,
    Capabilities,
}

pub(crate) fn goal(text: &str, recent_project: bool, recent_tab: bool) -> Goal {
    use Goal::*;
    let words = words_outside_quotes(text);
    let has = |stems: &[&str]| words.iter().any(|w| stems.iter().any(|s| w.starts_with(s)));
    let exact = |tokens: &[&str]| words.iter().any(|w| tokens.contains(&w.as_str()));
    if words.is_empty()
        || exact(&[
            "не",
            "нельзя",
            "никогда",
            "без",
            "пример",
            "объясни",
            "представь",
            "допустим",
            "example",
            "never",
            "don't",
            "don",
        ])
        || words
            .first()
            .is_some_and(|s| matches!(s.as_str(), "как" | "how"))
    {
        return General;
    }
    if words.windows(2).any(|w| {
        matches!(w[0].as_str(), "что" | "what")
            && matches!(w[1].as_str(), "такое" | "значит" | "is")
    }) {
        return General;
    }
    let shell = exact(&["bash", "shell", "powershell", "pwsh", "баш", "баше", "терминале", "терминал"]);
    let inspect = has(&[
        "прочт",
        "прочита",
        "посмотр",
        "проверь",
        "исслед",
        "изучи",
        "найд",
        "покаж",
        "проанализ",
        "разбер",
        "перечисл",
        "вывед",
        "сравни",
        "определи",
        "узнай",
        "подсчита",
        "посчита",
        "list",
        "read",
        "inspect",
        "check",
        "find",
        "search",
        "summar",
        "review",
        "scan",
    ]) || exact(&["сколько", "какие", "где", "что"]);
    let write = has(&[
        "напиш",
        "созда",
        "состав",
        "подготов",
        "реализ",
        "разработ",
        "сгенер",
        "write",
        "implement",
        "create",
    ]);
    let project = has(&[
        "проект",
        "репозит",
        "воркспейс",
        "исходник",
        "кодовой",
        "workspace",
        "repository",
        "repo",
        "project",
    ]) || (has(&["рабоч", "текущ", "открыт"])
        && has(&["папк", "каталог", "директор"]))
        || exact(&["readme", "cargo", "package", "src"]);
    let browser = has(&["вклад", "брауз", "страниц", "сайт", "browser"])
        || recent_tab && exact(&["там", "ней", "этой"]);
    if write
        && has(&[
            "скрипт",
            "функц",
            "программ",
            "парсер",
            "команд",
            "код",
            "script",
            "code",
            "function",
        ])
    {
        return Author;
    }
    let review_first = words
        .iter()
        .find(|word| {
            [
                "проверь",
                "исслед",
                "изучи",
                "проанализ",
                "сравни",
                "прочита",
                "посмотр",
                "напиш",
                "состав",
                "подготов",
                "созда",
            ]
            .iter()
            .any(|stem| word.starts_with(stem))
        })
        .is_some_and(|word| {
            [
                "проверь",
                "исслед",
                "изучи",
                "проанализ",
                "сравни",
                "прочита",
                "посмотр",
            ]
            .iter()
            .any(|stem| word.starts_with(stem))
        });
    if review_first
        && project
        && !browser
        && !has(&["интернет", "онлайн", "веб", "напомин", "вспомн", "обсужда"])
        && !text.contains("://")
        && local_path::explicit_paths(text, 1).is_empty()
        && write
        && has(&["отчет", "отчёт", "обзор", "резюме", "вывод", "сводк"])
        && !has(&["сохран", "файл", "документ", "созда"])
    {
        return Workspace;
    }
    if write && has(&["презентац", "слайд", "pptx", "presentation"]) {
        return Presentations;
    }
    if write
        && has(&[
            "документ",
            "стать",
            "доклад",
            "отчёт",
            "отчет",
            "docx",
            "report",
        ])
    {
        return Documents;
    }
    if exact(&["умеешь", "умеет", "способна", "возможности"])
        || (exact(&["есть", "доступ", "можешь"]) && exact(&["ли", "тебя", "тебе"]))
    {
        return Capabilities;
    }
    if (shell || project) && exact(&["запусти", "выполни", "run", "execute"]) && !write
    {
        return Execute;
    }
    if browser && !shell {
        return Browser;
    }
    if has(&["интернет", "онлайн", "веб", "напомин", "вспомн", "обсужда"])
        || text.contains("://")
        || !local_path::explicit_paths(text, 1).is_empty()
    {
        return General;
    }
    let continuation = recent_project
        && exact(&[
            "теперь",
            "там",
            "дальше",
            "ещё",
            "еще",
            "его",
            "этом",
            "него",
            "них",
            "then",
            "now",
        ]);
    let local = has(&["файл", "папк", "каталог", "директори", "file", "folder"]);
    let navigate = (exact(&["cd", "перейди", "зайди", "switch"])
        || words.windows(2).any(|p|p[0]=="change" && matches!(p[1].as_str(),"directory"|"folder"|"directories"|"to")))
        && (local || project || shell);
    if (inspect || navigate) && (shell || project || continuation || local) && !write {
        return Workspace;
    }
    General
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intent_precedes_topic() {
        use Goal::*;
        for (text, expected) in [
            ("Напиши Bash скрипт для поиска файлов проекта", Author),
            ("Найди в проекте точку входа", Workspace),
            ("Проверь файлы в рабочей папке", Workspace),
            ("Напиши презентацию про Bash", Presentations),
            ("Прочитай текущую вкладку с описанием проекта", Browser),
            ("Пример: «выполни в bash ls»", General),
            ("Не запускай bash в проекте", General),
            ("Что такое Bash?", General),
            (
                "Проанализируй проект и подготовь отчёт о зависимостях",
                Workspace,
            ),
            ("Напиши отчёт о проверке проекта", Documents),
            ("Объясни как запустить проект", General),
            ("Что мы обсуждали о проекте?", General),
            ("Выполни в Bash тесты проекта", Execute),
            ("Есть ли у тебя доступ к Bash?", Capabilities),
        ] {
            assert_eq!(goal(text, false, false), expected, "{text}")
        }
        assert_eq!(
            goal("Теперь посмотри там настройки", true, false),
            Workspace
        );
        assert_eq!(goal("Теперь посмотри там настройки", false, false), General);
    }
}
