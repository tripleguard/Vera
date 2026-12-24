//! Small, conservative contextual mini-widget reactions. No additional inference,
//! user text retention, logging or classification of streamed partial replies.
fn words(text: &str) -> Vec<String> {
    let normalized: String = text.to_lowercase().chars().map(|c| {
        if c == 'ё' { 'е' } else if c.is_alphanumeric() { c } else { ' ' }
    }).collect();
    normalized.split_whitespace().map(str::to_owned).collect()
}

fn unquoted(text: &str) -> bool {
    !text.contains(['«', '»', '"', '“', '”', '„', '‘', '’', '\'', '`', '\n', '\r', ':'])
}

// Grammar of short, addressed compliments/affection, rather than a substring
// lookup. Words outside this grammar prevent a reaction.
const COMPLIMENTS: &[&str] = &[
    "молодец", "умница", "умничка", "лучшая", "крутая", "красотка",
    "красава", "супер", "гений", "гениальная", "солнышко", "чудо", "прелесть",
    "потрясающая", "замечательная", "великолепная", "охуенная", "ахуенная",
    "красавица", "босс", "классная", "шикарная", "невероятная", "великая",
    "прекрасная", "прекрасна", "чудесная", "восхитительная", "очаровательная",
    "милая", "умная", "добрая", "талантливая", "любимая", "божественная",
    "шикарна", "великолепна", "восхитительна", "потрясающа", "крута", "славная",
    "неповторимая", "идеальная", "сокровище", "золото",
];
const MODIFIERS: &[&str] = &[
    "такая", "такой", "просто", "очень", "реально", "настоящая", "большая",
    "супер", "прям", "крайне", "безумно", "самая", "самый", "невероятно",
    "поистине", "действительно", "чертовски", "так", "сильно", "мега",
    "вообще", "абсолютно",
];
const ADDRESS: &[&str] = &["вера", "верочка", "вер", "верунь", "верушка", "вирочка"];
const INTERJECTIONS: &[&str] = &[
    "боже", "блин", "ого", "вау", "реально", "слушай", "бро", "офигеть",
    "ахуеть", "охуеть", "капец", "ну", "вот", "прям", "честно",
];

fn remove_prefix<'a, 'b>(mut t: &'a [&'b str], allowed: &[&str]) -> &'a [&'b str] {
    while t.first().is_some_and(|x| allowed.contains(x)) { t = &t[1..]; }
    t
}

fn gratitude(t: &[&str]) -> bool {
    let mut seen = false;
    let mut i = 0;
    while let Some(&word) = t.get(i) {
        if matches!(word, "спасибо" | "благодарю") { seen = true; }
        else if !matches!(word, "огромное" | "большое" | "тебе" | "тебя" | "вам" | "вас"
            | "сердечно" | "очень" | "сильно" | "реально" | "я" | "еще" | "раз")
            && !ADDRESS.contains(&word) && !INTERJECTIONS.contains(&word) { break; }
        i += 1;
    }
    seen && (t[i..].is_empty() || matches!(&t[i..],
        ["за", "помощь"] | ["за", "поддержку"] | ["за", "работу"] |
        ["за", "ответ"] | ["за", "все"] | ["от", "души"] | ["от", "всей", "души"]))
}

fn affectionate(t: &[&str]) -> bool {
    let mut t = t;
    if t.starts_with(&["как", "же"]) { t = &t[2..]; }
    if t.first() == Some(&"я") { t = &t[1..]; }
    t = remove_prefix(t, MODIFIERS);
    let before = t.first().is_some_and(|w| matches!(*w, "тебя" | "вас"));
    if before {
        t = remove_prefix(&t[1..], MODIFIERS);
    }
    if !t.first().is_some_and(|w| matches!(*w, "люблю" | "обожаю" | "ценю")) { return false; }
    t = remove_prefix(&t[1..], MODIFIERS);
    if !before {
        if !t.first().is_some_and(|w| matches!(*w, "тебя" | "вас")) { return false; }
        t = &t[1..];
    }
    t.is_empty() || t.iter().all(|w| {
        ADDRESS.contains(w) || MODIFIERS.contains(w) || INTERJECTIONS.contains(w) ||
            matches!(*w, "спасибо" | "огромное" | "большое" | "всегда")
    }) || matches!(t,
        ["и", "обожаю"] | ["и", "люблю"] | ["и", "ценю"] |
        ["всем", "сердцем"] | ["от", "всей", "души"] | ["за", "помощь"])
}

fn english_reaction(text: &str, praise: bool) -> bool {
    if text.chars().count() > 160 || text.contains(['"', '«', '»', '“', '”', '`', ':', '\n', '\r']) || (praise && text.contains('?')) { return false; }
    let normalized = text.trim().trim_end_matches(['.', '!', '?', '❤', '\u{fe0f}']).trim().to_ascii_lowercase().replace('’', "'");
    let s = normalized.strip_prefix("hey vera, ").or_else(|| normalized.strip_prefix("vera, ")).or_else(|| normalized.strip_prefix("vera ")).unwrap_or(&normalized);
    let s = s.strip_suffix(", vera").or_else(|| s.strip_suffix(" vera")).unwrap_or(s);
    if praise { matches!(s, "thank you" | "thanks" | "thanks so much" | "thank you so much" | "thank you for your help" | "great job" | "well done" | "you did a great job" | "i love you" | "love you" | "i adore you" | "you're amazing" | "you are amazing" | "you're awesome" | "you are awesome" | "you rock" | "you're the best" | "you are the best" | "you are so cool" | "you're so cool" | "you're wonderful" | "you are wonderful") }
    else { matches!(s, "could you clarify what you mean" | "what do you mean" | "can you clarify your request" | "could you clarify your request" | "could you explain what you mean" | "i'm not sure what you mean" | "i'm not sure i understand your request" | "i don't understand what you mean") }
}

fn praise(text: &str) -> bool {
    if english_reaction(text, true) { return true; }
    // Limit to short conversational utterances, not quoted material, questions,
    // prompts to compose praise or comparisons of other people/things.
    if text.chars().count() > 160 || text.contains('?') || !unquoted(text) { return false; }
    let tokens = words(text);
    if tokens.len() > 18 || tokens.iter().any(|w| matches!(w.as_str(), "не" | "нет" | "никогда" | "но")) {
        return false;
    }
    let mut t: Vec<&str> = tokens.iter().map(String::as_str).collect();
    while t.first().is_some_and(|x| ADDRESS.contains(x) || INTERJECTIONS.contains(x)) { t.remove(0); }
    if gratitude(&t) || affectionate(&t) { return true; }
    // A thank-you may also introduce a separate addressed compliment.
    while t.first().is_some_and(|x| matches!(*x,"спасибо" | "огромное" | "большое") ||
        ADDRESS.contains(x) || INTERJECTIONS.contains(x)) { t.remove(0); }
    if t.starts_with(&["какая", "же", "ты"]) || t.starts_with(&["какой", "же", "ты"]) ||
        t.starts_with(&["как", "же", "ты"]) { t.drain(..2); }
    if t.starts_with(&["какая", "ты"]) || t.starts_with(&["какой", "ты"]) { t.remove(0); }
    let addressed = t.first() == Some(&"ты") || t.first() == Some(&"вы");
    if addressed { t.remove(0); }
    if addressed && t.starts_with(&["у", "меня"]) { t.drain(..2); }
    if addressed && t.first() == Some(&"мне") { t.remove(0); }
    // "Ты супер" is itself praise; don't consume its last word as a modifier.
    while t.len() > 1 && MODIFIERS.contains(&t[0]) { t.remove(0); }
    if t.is_empty() { return false; }
    let mut n = 0;
    if COMPLIMENTS.contains(&t[0]) { n = 1; }
    // A standalone adverb isn't directed at the assistant unless followed by
    // "справилась/сделала/помогла", or explicitly addressed with "ты".
    let adverbs = ["отлично", "классно", "здорово", "круто", "потрясающе", "идеально",
        "ахуенно", "охуенно", "замечательно", "шикарно", "прекрасно", "великолепно"];
    if n == 0 && adverbs.contains(&t[0]) {
        if t.get(1).is_some_and(|x| ["справилась", "сделала", "помогла", "поработала"].contains(x)) {
            n = 2;
        } else if addressed { n = 1; }
    }
    if n == 0 && addressed && t.first().is_some_and(|x| matches!(*x, "помогла" | "выручила")) { n = 1; }
    if n == 0 { return false; }
    let tail = &t[n..];
    // Only complimentary tails, not third-party subjects or more instructions.
    tail.iter().all(|word| ADDRESS.contains(word) || MODIFIERS.contains(word) ||
        INTERJECTIONS.contains(word) || COMPLIMENTS.contains(word) ||
        matches!(*word, "спасибо" | "огромное" | "большое" | "ебаный" | "ебаная")) ||
        gratitude(tail) || matches!(tail, ["в", "мире"] | ["за", "помощь"] | ["за", "все"]) ||
        (tail.first() == Some(&"и") && !tail[1..].is_empty() &&
            tail[1..].iter().all(|w| COMPLIMENTS.contains(w) || MODIFIERS.contains(w)))
}

fn puzzled(text: &str) -> bool {
    if english_reaction(text, false) { return true; }
    // Only an explicit first-person inability to parse the requested intention,
    // or an explicit request to explain that intention. "Уточни город" and
    // "не смогла открыть файл" are not confusion about intent.
    let beginning: String = text.chars().take(360).collect();
    if !unquoted(&beginning) { return false; }
    let tokens = words(&beginning);
    let mut t: Vec<&str> = tokens.iter().map(String::as_str).collect();
    while t.first().is_some_and(|x| ["извини", "прости", "извините", "пожалуйста", "хм", "эм"].contains(x)) {
        t.remove(0);
    }
    let joined = t.join(" ");
    let prefixes = [
        "я не поняла", "не поняла", "я не совсем поняла", "не совсем поняла",
        "я не до конца поняла", "не до конца поняла", "я не понимаю", "не понимаю",
        "я не совсем понимаю", "не совсем понимаю", "мне не совсем понятно", "мне непонятно",
        "мне не понятно", "я не уверена что правильно поняла", "не уверена что правильно поняла",
        "я не уверена что поняла", "не уверена что поняла",
        "можешь уточнить", "можете уточнить", "уточни пожалуйста", "уточните пожалуйста",
        "уточни", "уточните", "можешь пояснить", "можете пояснить",
        "поясни пожалуйста", "поясните пожалуйста", "поясни", "поясните",
    ];
    let Some(rest) = prefixes.iter().find_map(|p| joined.strip_prefix(p)
        .filter(|s| s.is_empty() || s.starts_with(' '))) else { return false; };
    let rest = rest.trim_start();
    let rest = rest.strip_prefix("пожалуйста ").unwrap_or(rest);
    let intent = [
        "что ты имеешь в виду", "что вы имеете в виду", "что именно ты имеешь в виду",
        "что именно вы имеете в виду", "что ты имел в виду", "что ты имела в виду",
        "что вы имели в виду", "что именно ты имел в виду", "что именно ты имела в виду",
        "что именно вы имели в виду", "что ты хочешь", "что именно ты хочешь",
        "что вы хотите", "что именно вы хотите", "чего ты хочешь", "чего вы хотите",
        "что нужно сделать", "что именно нужно сделать", "что от меня требуется",
        "твой запрос", "ваш запрос", "твою просьбу", "вашу просьбу",
        "смысл твоего запроса", "смысл вашего запроса", "что требуется от меня",
    ];
    intent.iter().any(|p| rest == *p || rest.strip_prefix(p).is_some_and(|s| s.starts_with(' ')))
}

pub fn classify(user: &str, assistant: &str) -> Option<&'static str> {
    if praise(user) { Some("shy") }
    else if puzzled(assistant) { Some("puzzled") }
    else { None }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn english_reactions_are_addressed_and_not_quoted() {
        assert_eq!(classify("Vera, I love you!", ""), Some("shy"));
        assert_eq!(classify("You’re the best!", ""), Some("shy"));
        assert_eq!(classify("Translate \"I love you\"", ""), None);
        assert_eq!(classify("I love music", ""), None);
        assert_eq!(classify("Solve it", "Could you clarify what you mean?"), Some("puzzled"));
    }

    #[test]
    fn direct_praise_is_not_arbitrary_positive_text() {
        for s in ["Вера, ты молодец!", "Ты просто умничка!", "Молодец ❤️", "Ты супер!",
            "Боже, ты просто босс ебаный", "Верочка, спасибо, ты самая лучшая!",
            "Ты отлично справилась", "Я тебя обожаю!", "Я тебя люблю ❤️", "Люблю тебя, Вера",
            "Вера, я просто обожаю тебя", "Я очень сильно тебя люблю", "Ты крутая", "Ты лучшая",
            "Ты самая лучшая", "Ты просто супер", "Ты прекрасная", "Ты шикарная", "Вера, умница",
            "Ты великая", "Спасибо", "Огромное спасибо!", "Спасибо тебе большое за помощь!",
            "Благодарю тебя от души", "Какая же ты умница", "Ты у меня самая лучшая в мире",
            "Ты мне очень помогла", "Ты крутая и шикарная", "Какая-то фраза"] {
            if s == "Какая-то фраза" { assert!(!praise(s)); } else { assert!(praise(s), "{s}"); }
        }
        for s in ["Коля молодец", "Ты не молодец", "Напиши «ты молодец»", "Переведи: ты молодец",
            "Ты молодец?", "Ты молодец, но сделай еще", "Как сказать молодец?",
            "Я не люблю тебя", "Я тебя не обожаю", "Я люблю музыку", "Обожаю котиков",
            "Напиши я тебя люблю", "Переведи: я тебя люблю", "Мама сказала я тебя люблю",
            "Я тебя люблю?", "Я тебя люблю но сделай еще", "Спектакль Я тебя люблю",
            "Он говорит спасибо", "Спасибо за ничего", "Спасибо за объяснение фильма и опиши еще",
            "Люблю тебя как персонажа в книге", "Я тебе не благодарен",
            "Отличный телефон", "Молодец программист", "Скажи другу ты молодец", "Ты молодец в кавычках",
            "Она такая умница", "Молодец: Алексей", "Ты просто модель, а Алексей молодец"] {
            assert!(!praise(s), "{s}");
        }
    }
    #[test]
    fn explicit_uncertainty_about_intent_only() {
        for s in ["Я не совсем поняла, что ты имел в виду. Можешь уточнить?",
            "Не поняла твой запрос. Объясни, пожалуйста.",
            "Уточни, пожалуйста, что именно ты хочешь сделать?",
            "Извини, я не уверена, что правильно поняла твою просьбу.",
            "Можешь пояснить, что ты имеешь в виду?"] { assert!(puzzled(s), "{s}"); }
        for s in ["Как дела?", "Уточни город", "Я не смогла открыть файл",
            "Я не поняла, почему сервер недоступен", "Не знаю ответ", "Ты не поняла?",
            "Пример: «Я не поняла твой запрос»", "Он сказал, что не поняла запрос",
            "Я не поняла команды из документа", "Уточни, пожалуйста, адрес доставки"] {
            assert!(!puzzled(s), "{s}");
        }
    }
}

