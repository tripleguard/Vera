use super::*;

#[derive(Debug, PartialEq)]
enum Intent {
    List,
    Import {
        operation: &'static str,
        url: Option<String>,
    },
    Draft,
    Manage(&'static str),
    Mode,
    Slash(String, Option<String>),
}

// Parse only a bounded leading imperative. In particular no matching commands inside prose,
// URLs, fenced examples, copied pages, negations or a quoted instruction.
fn intent(text: &str) -> Option<Intent> {
    let header = text.trim().lines().next()?.trim();
    if header.is_empty()
        || header.len() > 4096
        || !header.starts_with(|c: char| c.is_alphabetic() || c == '/')
    {
        return None;
    }
    if let Some(t) = header.strip_prefix('/') {
        let mut w = t.split_whitespace();
        let name = w.next()?.to_lowercase();
        if matches!(
            name.as_str(),
            "plan"
                | "план"
                | "продолжить"
                | "забыть-план"
                | "resume"
                | "continue"
                | "forget-plan"
                | "changes"
                | "terminal"
                | "stop-terminal"
                | "изменения"
                | "терминал"
                | "стоп-терминал"
                | "undo"
                | "откат"
                | "compact"
                | "сжать"
                | "memory"
                | "память"
        ) {
            return None;
        }
        let mode = w.next().map(str::to_lowercase);
        return (w.next().is_none() && valid_name(&name)).then_some(Intent::Slash(name, mode));
    }
    // Most chat turns are not management commands: inspect only the first word, not the whole query.
    let verb = header
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-'))
        .filter(|w| !w.is_empty())
        .take(8)
        .map(str::to_lowercase)
        .find(|w| {
            !matches!(
                w.as_str(),
                "vera" | "вера" | "пж" | "пожалуйста" | "бро" | "please" | "мне"
            )
        })?;
    let verb = verb.as_str();
    if !matches!(
        verb,
        "установи"
            | "добавь"
            | "импортируй"
            | "install"
            | "import"
            | "обнови"
            | "update"
            | "создай"
            | "create"
            | "покажи"
            | "список"
            | "перечисли"
            | "list"
            | "show"
            | "удали"
            | "remove"
            | "откати"
            | "rollback"
            | "включи"
            | "выключи"
            | "отключи"
            | "активируй"
            | "вруби"
            | "enable"
            | "disable"
            | "activate"
            | "deactivate"
    ) {
        return None;
    }
    let words = words(header);
    let skill_word = words.iter().any(|w| {
        matches!(
            w.as_str(),
            "skill"
                | "skills"
                | "навык"
                | "навыки"
                | "навыков"
                | "скилл"
                | "скил"
                | "скиллы"
                | "скиллов"
                | "скилла"
        )
    });
    match verb {
        "установи" | "добавь" | "импортируй" | "install" | "import" | "обнови" | "update"
            if skill_word =>
        {
            let operation = if matches!(verb, "обнови" | "update") {
                "update"
            } else {
                "install"
            };
            let mut urls = header
                .split_whitespace()
                .map(|w| {
                    w.trim_matches(|c| {
                        matches!(c, '<' | '>' | '(' | ')' | ',' | '!' | '.' | '?' | '[' | ']')
                    })
                })
                .filter(|w| w.starts_with("https://") || w.starts_with("http://"));
            let url = urls.next().map(str::to_owned);
            if urls.next().is_some() {
                None
            } else {
                Some(Intent::Import { operation, url })
            }
        }
        "создай" | "create" if skill_word => Some(Intent::Draft),
        "покажи" | "список" | "перечисли" | "list" | "show" if skill_word => {
            Some(Intent::List)
        }
        "удали" | "remove" | "откати" | "rollback" if skill_word => {
            Some(Intent::Manage(if matches!(verb, "откати" | "rollback") {
                "rollback"
            } else {
                "remove"
            }))
        }
        "включи" | "выключи" | "отключи" | "активируй" | "вруби" | "enable" | "disable"
        | "activate" | "deactivate" => Some(Intent::Mode),
        _ => None,
    }
}
fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && !matches!(c, '_' | '-'))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}
fn draft(text: &str) -> Option<String> {
    let first = text.lines().next()?.trim();
    let body = text.lines().skip(1).collect::<Vec<_>>().join("\n");
    let body = body.trim();
    if body.starts_with("---\n") || body.starts_with("---\r\n") {
        return Some(body.to_owned());
    }
    let (left, right) = first.split_once(':').unwrap_or((first, ""));
    let name = left
        .split_whitespace()
        .last()?
        .trim_matches(['@', '"', '\'', '«', '»'])
        .to_lowercase();
    if !valid_name(&name) || matches!(name.as_str(), "навык" | "скилл" | "skill") {
        return None;
    }
    let instructions = format!("{}\n{}", right.trim(), body);
    let instructions = instructions.trim();
    if instructions.is_empty() {
        return None;
    }
    Some(format!(
        "---\nname: {name}\ndescription: {}\n---\n{instructions}",
        serde_json::to_string(&format!("User-defined skill: {name}")).ok()?
    ))
}

impl Kernel {
    pub(crate) fn skill_native_request(&self, r: &Request) -> bool {
        !r.voice_input
            && !r.background_voice
            && !r.task_id.starts_with("scheduled-")
            && matches!(
                intent(&r.text),
                Some(Intent::Import { .. } | Intent::Draft | Intent::List | Intent::Manage(_))
            )
    }
    pub(crate) fn skill_slash(&self, text: &str) -> bool {
        matches!(intent(text),Some(Intent::Slash(name,_)) if skills::catalog(&self.profile_dir).contains_key(&name))
    }
    pub(crate) fn skill_control(
        &self,
        inner: &Inner,
        r: &Request,
        attached: Option<&crate::attachments::Context>,
    ) -> Option<String> {
        let cmd = intent(&r.text)?;
        let l = inner.language;
        let catalog = || skills::catalog(&self.profile_dir);
        let ws = words(r.text.lines().next().unwrap_or(""));
        let known = || {
            let cat = catalog();
            ws.iter().find(|w| cat.contains_key(w.as_str())).cloned()
        };
        let review = |action: Value| {
            self.emit(Event::SkillReview {
                session_id: r.session_id.clone(),
                task_id: r.task_id.clone(),
                action,
            });
            l.pick("Откройте предпросмотр навыка. Изменения применятся только после вашего подтверждения.","Review the skill. No changes are made until you confirm.").to_owned()
        };
        let mode = |name: &str, requested: Option<&str>, off: bool, global: bool| {
            if off {
                let current = if global {
                    global_binding(&inner.history)
                } else {
                    binding(&inner.history, &r.session_id)
                };
                match current {
                    Ok(Some(ref selected)) if !selected.name.eq_ignore_ascii_case(name) => {
                        return l
                            .pick(
                                if global {
                                    "Этот навык не активен глобально."
                                } else {
                                    "Этот навык не активен в данном чате."
                                },
                                if global {
                                    "This skill is not globally active."
                                } else {
                                    "This skill is not active in this chat."
                                },
                            )
                            .to_owned()
                    }
                    Err(e) => return e,
                    _ => {}
                }
            }
            let result = if global {
                self.set_skill_global(inner, (!off).then_some(name), requested)
            } else {
                self.set_skill_session(inner, &r.session_id, (!off).then_some(name), requested)
            };
            match result {
                Err(e) => e,
                Ok(_) if off && global => l
                    .pick(
                        "Глобальный режим выключен. Явные настройки отдельных чатов сохранены.",
                        "Global mode is off. Explicit per-chat selections are unchanged.",
                    )
                    .into(),
                Ok(_) if off => l
                    .pick(
                        "Режим навыка выключен в этом чате. Сам навык остался установлен.",
                        "Skill mode is off in this chat. The skill remains installed.",
                    )
                    .into(),
                Ok(state) => format!(
                    "{} @{name}{}.",
                    if global {
                        l.pick("Во всех чатах включён", "Enabled across all chats:")
                    } else {
                        l.pick("В этом чате включён", "Enabled in this chat:")
                    },
                    state["mode"]
                        .as_str()
                        .map(|m| format!(" ({m})"))
                        .unwrap_or_default()
                ),
            }
        };
        Some(match cmd {
            Intent::Import { operation, url } => {
                if let Some(url) = url {
                    if !url.starts_with("https://github.com/") {
                        l.pick(
                            "Пришлите ссылку на публичный репозиторий github.com.",
                            "Supply a public github.com repository URL.",
                        )
                        .into()
                    } else if operation == "update" {
                        let Some(name) = known() else {
                            return Some(
                                l.pick(
                                    "Укажите имя установленного навыка для обновления.",
                                    "Name the installed skill to update.",
                                )
                                .into(),
                            );
                        };
                        review(json!({"type":"refresh","name":name}))
                    } else {
                        review(json!({"type":"discover","url":url}))
                    }
                } else if let Some(a) = attached.filter(|a| a.name.eq_ignore_ascii_case("SKILL.md"))
                {
                    review(
                        json!({"type":"preview","operation":operation,"name":if operation=="update"{known()}else{None},"attachment_id":a.id,"session_id":r.session_id}),
                    )
                } else if operation == "update" {
                    if let Some(name) = known() {
                        review(json!({"type":"refresh","name":name}))
                    } else {
                        l.pick(
                            "Укажите имя установленного навыка.",
                            "Name the installed skill.",
                        )
                        .into()
                    }
                } else if let Some(content) = r
                    .text
                    .split_once('\n')
                    .map(|(_, b)| b.trim())
                    .filter(|b| b.starts_with("---\n") || b.starts_with("---\r\n"))
                {
                    review(json!({"type":"preview","operation":"install","content":content}))
                } else {
                    l.pick(
                        "Прикрепите SKILL.md или пришлите ссылку на публичный репозиторий GitHub.",
                        "Attach SKILL.md or supply a public GitHub repository URL.",
                    )
                    .into()
                }
            }
            Intent::Draft => {
                if let Some(content) = draft(&r.text) {
                    review(json!({"type":"preview","operation":"install","content":content}))
                } else {
                    l.pick("Укажите имя и правила. Например: «Создай навык brief: отвечай тремя короткими пунктами».","Give a name and instructions, e.g. ‘Create skill brief: answer in three short bullets’.").into()
                }
            }
            Intent::List => match self.skill_list(l) {
                Ok(v) => v["skills"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        format!(
                            "@{}{}: {}",
                            s["name"].as_str().unwrap_or(""),
                            if s["enabled"] == false {
                                l.pick(" (отключён)", " (disabled)")
                            } else {
                                ""
                            },
                            s["description"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                Err(e) => e,
            },
            Intent::Manage(op) => {
                // Disabled entries are intentionally absent from the activation catalog,
                // but remain eligible for a reviewed removal or rollback.
                let registry = match self.skill_list(l) {
                    Ok(v) => v,
                    Err(e) => return Some(e),
                };
                let name = ws.iter().find(|w| {
                    registry["skills"]
                        .as_array()
                        .is_some_and(|rows| rows.iter().any(|r| r["name"] == w.as_str()))
                });
                if let Some(name) = name {
                    review(json!({"type":"preview","operation":op,"name":name}))
                } else {
                    l.pick("Укажите имя навыка.", "Name the skill.").into()
                }
            }
            Intent::Slash(name, argument) => {
                let known = catalog().contains_key(&name);
                if !known {
                    return None;
                }
                mode(
                    &name,
                    argument.as_deref(),
                    argument.as_deref() == Some("off"),
                    false,
                )
            }
            Intent::Mode => {
                let name = known();
                let skill_word = ws
                    .iter()
                    .any(|s| matches!(s.as_str(), "навык" | "скилл" | "skill"));
                if !skill_word && name.is_none() {
                    return None;
                }
                let off = ws.iter().any(|s| {
                    matches!(
                        s.as_str(),
                        "disable" | "deactivate" | "выключи" | "отключи" | "off"
                    )
                });
                let global = ws
                    .iter()
                    .any(|s| matches!(s.as_str(), "глобально" | "globally" | "global"))
                    || ws.windows(2).any(|p| {
                        matches!(
                            (p[0].as_str(), p[1].as_str()),
                            (
                                "всех",
                                "чатах" | "чатов" | "сессиях" | "сессий" | "диалогах" | "диалогов"
                            ) | ("all", "chats" | "sessions" | "conversations")
                        )
                    });
                let session = global
                    || ws.iter().any(|s| {
                        matches!(
                            s.as_str(),
                            "чате"
                                | "диалога"
                                | "диалоге"
                                | "сессии"
                                | "session"
                                | "chat"
                                | "mode"
                                | "режиме"
                        )
                    });
                if skill_word && !session && off {
                    return Some(if let Some(n) = name {
                        review(json!({"type":"preview","operation":"disable","name":n}))
                    } else {
                        l.pick("Укажите имя навыка.", "Name the skill.").into()
                    });
                }
                let Some(name) = name else {
                    // Disabled skills are absent from catalog; registry metadata may be used for a review, not activation.
                    if !off && skill_word && !session {
                        if let Ok(v) = self.skill_list(l) {
                            if let Some(n) = v["skills"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|s| s["enabled"] == false)
                                .filter_map(|s| s["name"].as_str())
                                .find(|n| ws.iter().any(|w| w == n))
                            {
                                return Some(review(
                                    json!({"type":"preview","operation":"enable","name":n}),
                                ));
                            }
                        }
                    }
                    return Some(
                        l.pick("Укажите имя доступного навыка.", "Name an available skill.")
                            .into(),
                    );
                };
                let requested = ws
                    .windows(2)
                    .find(|p| matches!(p[0].as_str(), "режиме" | "режим" | "mode"))
                    .map(|p| p[1].as_str())
                    .or_else(|| {
                        ws.windows(2)
                            .find(|p| p[0] == name)
                            .map(|p| p[1].as_str())
                            .filter(|m| catalog().get(&name).is_some_and(|s| s.mode_supported(m)))
                    });
                mode(&name, requested, off, global)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_request_not_quoted_or_advice() {
        for s in [
            "установи пж скилл в себя https://github.com/DietrichGebert/ponytail",
            "Вера, установи себе этот навык",
            "please install this skill",
        ] {
            assert!(matches!(intent(s), Some(Intent::Import { .. })))
        }
        for s in [
            "Как установить навык?",
            "Не установи навык",
            "Explain how to install this skill",
            "Он сказал: установи скилл",
            "‘Install this skill’",
            "Прочитай: установи навык",
        ] {
            assert_eq!(intent(s), None, "{s}")
        }
    }
    #[test]
    fn draft_preserves_user_body() {
        let s = draft("Создай навык brief: три коротких пункта").unwrap();
        assert!(s.ends_with("\nтри коротких пункта"));
        assert!(draft("создай навык").is_none());
    }
}
