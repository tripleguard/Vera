use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Ru,
    En,
}
impl Language {
    pub fn from_config(value: &Value) -> Self {
        if value.pointer("/interface/language").and_then(Value::as_str) == Some("en") { Self::En } else { Self::Ru }
    }
    pub const fn is_en(self) -> bool { matches!(self, Self::En) }
    pub const fn as_str(self) -> &'static str { match self { Self::Ru => "ru", Self::En => "en" } }
    pub fn memory_key<'a>(self, key: &'a str) -> &'a str {
        if !self.is_en() { return key; }
        match key { "имя" => "name", "город" => "city", "возраст" => "age", "работа" => "occupation", other => other }
    }
    pub fn pick<'a>(self, ru: &'a str, en: &'a str) -> &'a str { if self.is_en() { en } else { ru } }
}
