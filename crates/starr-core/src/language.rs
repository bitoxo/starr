//! The UI languages Starr ships. The web UI lists the same ones
//! (`web/src/locales/index.ts`): a language is added to both in the same
//! change, once all of its strings are translated, and the emails Starr
//! sends speak every language listed here.

/// A shipped UI language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Language {
    /// The source language and the fallback.
    #[default]
    English,
    German,
}

impl Language {
    /// Every shipped language, in the order the web UI lists them.
    pub const ALL: [Self; 2] = [Self::English, Self::German];

    /// The language code, as stored and as the web UI uses it.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
        }
    }

    /// The shipped language with exactly this code.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }

    /// The language of a stored code; a missing or no longer shipped one
    /// falls back to English.
    #[must_use]
    pub fn or_default(code: Option<&str>) -> Self {
        code.and_then(Self::from_code).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn codes_round_trip_and_unknown_ones_fall_back_to_english() {
        for language in Language::ALL {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
        assert_eq!(Language::from_code("DE"), None);
        assert_eq!(Language::or_default(Some("de")), Language::German);
        assert_eq!(Language::or_default(Some("fr")), Language::English);
        assert_eq!(Language::or_default(None), Language::English);
    }
}
