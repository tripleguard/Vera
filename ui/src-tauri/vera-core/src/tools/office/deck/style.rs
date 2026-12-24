use super::Slide;

/// Constrain hue variation to legible, designed pairs; never choose unrelated colors
/// per slide. An explicit, previously supported theme still wins.
pub(super) struct Style {
    pub family: &'static str,
    pub bg: &'static str,
    pub ink: &'static str,
    pub muted: &'static str,
    pub panel: &'static str,
    pub accent: String,
    pub display: &'static str,
    pub seed: u32,
}
impl Style {
    pub(super) fn choose(theme: &str, slides: &[Slide]) -> Option<Self> {
        let title = slides
            .iter()
            .take(6)
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let seed = title.bytes().fold(2166136261u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(16777619)
        });
        let has = |words: &[&str]| words.iter().any(|w| title.contains(w));
        let families = ["ocean", "forest", "violet", "sand"];
        let family = match theme {
            "" | "auto"
                if has(&[
                    "forest",
                    "water",
                    "energy",
                    "ecolog",
                    "soil",
                    "лес",
                    "энерг",
                    "природ",
                    "водо",
                    "растен",
                    "климат",
                ]) =>
            {
                "forest"
            }
            "" | "auto"
                if has(&[
                    "design",
                    "cultur",
                    "literat",
                    "history",
                    "histor",
                    "museum",
                    "искусств",
                    "архитект",
                    "истори",
                    "музе",
                    "культур",
                ]) =>
            {
                "sand"
            }
            "" | "auto"
                if has(&[
                    "server",
                    "data",
                    "network",
                    "latency",
                    "software",
                    "сервер",
                    "инфраструкт",
                    "сети",
                    "сеть",
                    "данны",
                    "задерж",
                ]) =>
            {
                "ocean"
            }
            "" | "auto" => families[seed as usize % 4],
            "white" | "light_blue" | "ocean" => "ocean",
            "midnight" => "midnight",
            "mint" | "forest" => "forest",
            "lavender" | "violet" => "violet",
            "beige" | "sand" => "sand",
            _ => return None,
        };
        let (bg, ink, muted, panel, hues, display) = match family {
            "forest" => (
                "F1F4ED",
                "17382F",
                "3E5D51",
                "DFE9DB",
                ["17634F", "2A6855", "366747", "236567"],
                "Georgia",
            ),
            "sand" => (
                "FBF5EA",
                "3B2820",
                "70513F",
                "F0E2CE",
                ["994B2F", "904C36", "8B473B", "985034"],
                "Georgia",
            ),
            "violet" => (
                "F6F2F9",
                "342840",
                "654F72",
                "EAE1F0",
                ["775285", "724F95", "7D485C", "724475"],
                "Segoe UI Semibold",
            ),
            "midnight" => (
                "101724",
                "F5F8FC",
                "C1CDDC",
                "213148",
                ["89D4E1", "98D1FC", "96D2CA", "ABD6F2"],
                "Segoe UI Semibold",
            ),
            _ => (
                "F1F5F7",
                "152D40",
                "405D71",
                "DFE9EE",
                ["146985", "216080", "285A80", "18646D"],
                "Segoe UI Semibold",
            ),
        };
        Some(Self {
            family,
            bg,
            ink,
            muted,
            panel,
            accent: hues[(seed >> 8) as usize % 4].into(),
            display,
            seed,
        })
    }
}
