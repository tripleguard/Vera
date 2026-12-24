//! A request to reveal Vera's interactive CMD. This action never accepts shell input.
use regex::Regex;
use std::sync::LazyLock;

pub(crate) const NAME: &str = "open_terminal_panel";

static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!(
    r"^(?:(?:вера|vera|бро|ну|пожалуйста|please|can you|could you|можешь|можно|давай|еще раз(?: повторяю)?|повторяю|once again) )*",
    r"(?:открой(?:те)?|открыть|откроешь|покажи(?:те)?|запусти(?:те)?|запустить|open|show|launch|start) ",
    r"(?:(?:мне|пожалуйста|please|the|a|an|my|встроенный|встроенную|встроенную панель|панель|built in|integrated|workspace) )*",
    r"(?:терминал(?:а)?|консоль|командную строку|cmd|terminal(?: panel)?|command prompt|console)",
    r"(?: (?:проекта|веры|пожалуйста|please|for me|in vera|в вере|again|еще раз))*$"
)).unwrap());

const TOKENS: &[&str] = &["открой", "откройте", "запусти", "запустите", "покажи", "покажите",
    "открыть", "запустить", "open", "show", "launch", "start", "терминал", "консоль", "terminal", "console"];

fn correct_key_repeat(word: &str) -> &str {
    // Correct one duplicated key in a known action/target, not arbitrary shell syntax.
    if TOKENS.contains(&word) { return word }
    let mut previous = None;
    for (offset, ch) in word.char_indices() {
        if previous == Some(ch) {
            let suffix = &word[offset + ch.len_utf8()..];
            if let Some(found) = TOKENS.iter().find(|key| key.len() + ch.len_utf8() == word.len()
                    && key.starts_with(&word[..offset]) && key.ends_with(suffix)) {
                return found;
            }
        }
        previous = Some(ch);
    }
    word
}

pub(crate) fn requested(text: &str) -> bool {
    if text.len() > 320 || text.chars().any(|c| c.is_control()) { return false; }
    let lower = text.trim().trim_end_matches(['.', '!', '?']).to_lowercase().replace('ё', "е");
    if lower.chars().any(|c| !c.is_alphabetic() && !matches!(c,' '|','|'-'|'—'|'–')) { return false; }
    let words: Vec<_> = lower.split(|c:char| c==' ' || matches!(c,','|'-'|'—'|'–'))
        .filter(|s| !s.is_empty()).map(correct_key_repeat).collect();
    OPEN.is_match(&words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_request_to_reveal_the_fixed_panel_is_allowed() {
        for s in ["запуусти терминал","еще раз повторяю - запусти терминал","Вера, открой мне командную строку!",
            "можешь показать отчет?","Can you launch the integrated terminal, please?", "Open the command prompt", "Покажи встроенную консоль","oppen terminal"] {
            if s=="можешь показать отчет?" {assert!(!requested(s));} else {assert!(requested(s),"{s}");}
        }
        for s in ["не запусти терминал","не открывай терминал","do not start terminal", "как открыть терминал",
            "объясни команду «запусти терминал»","'open terminal'","open terminal and run a test","запусти терминал с аргументами",
            "напиши программу для терминала","выполни команду в терминале","Start-Process powershell",
            "open terminal; echo hi","open terminal\necho hi","terminal", "я вчера открыл терминал"] {
            assert!(!requested(s),"{s}");
        }
    }
}
