//! The languages. The build script includes this file too.

/// A language the app has a catalog for, in the order of `APP_LOCALES`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum Locale {
    /// The language the source is written in, and the one the others fall back to.
    #[default]
    En,
    ZhCn,
    ZhTw,
    Fr,
    De,
    It,
    Es,
    Ja,
    Ko,
    Ru,
    PtBr,
    Tr,
    Pl,
    Cs,
    Hu,
}

impl Locale {
    pub const COUNT: usize = 15;

    pub const ALL: [Self; Self::COUNT] = [
        Self::En,
        Self::ZhCn,
        Self::ZhTw,
        Self::Fr,
        Self::De,
        Self::It,
        Self::Es,
        Self::Ja,
        Self::Ko,
        Self::Ru,
        Self::PtBr,
        Self::Tr,
        Self::Pl,
        Self::Cs,
        Self::Hu,
    ];

    /// The code settings and catalog folders use: `en`, `zh-CN`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::Fr => "fr",
            Self::De => "de",
            Self::It => "it",
            Self::Es => "es",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Ru => "ru",
            Self::PtBr => "pt-BR",
            Self::Tr => "tr",
            Self::Pl => "pl",
            Self::Cs => "cs",
            Self::Hu => "hu",
        }
    }

    /// The language with exactly this code.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|locale| locale.code() == code)
    }
}
