//! Instance-wide settings an admin chooses, kept in `app_meta` (no schema
//! of their own).

use starr_core::catalog::{
    ContentLanguage, DEFAULT_CONTENT_LANGUAGE, MediaKind, content_language, reads_content_language,
};

use crate::{Database, DbError};

/// `app_meta` key of the instance's content language.
const CONTENT_LANGUAGE_KEY: &str = "content_language";

impl Database {
    /// The instance's content language: the language movie and series
    /// data (titles, overviews, posters) is read in. English until an
    /// admin chooses another; a stored code that is no longer offered
    /// reads as English too.
    pub async fn content_language(&self) -> Result<&'static ContentLanguage, DbError> {
        let stored = self.meta_get(CONTENT_LANGUAGE_KEY).await?;
        Ok(stored
            .as_deref()
            .and_then(content_language)
            .unwrap_or(&DEFAULT_CONTENT_LANGUAGE))
    }

    /// The language to read a title of `kind` in: the content language
    /// for movies and series, English for every other catalog.
    pub async fn content_language_for(&self, kind: MediaKind) -> Result<&'static str, DbError> {
        if reads_content_language(kind) {
            Ok(self.content_language().await?.code)
        } else {
            Ok(DEFAULT_CONTENT_LANGUAGE.code)
        }
    }

    /// Store the instance's content language (one of
    /// [`starr_core::catalog::CONTENT_LANGUAGES`]).
    pub async fn set_content_language(&self, language: &ContentLanguage) -> Result<(), DbError> {
        self.meta_set(CONTENT_LANGUAGE_KEY, language.code).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn content_language_defaults_to_english_and_is_stored() {
        let db = Database::open_in_memory().await.unwrap();
        assert_eq!(db.content_language().await.unwrap().code, "en-US");

        let german = content_language("de-DE").unwrap();
        db.set_content_language(german).await.unwrap();
        assert_eq!(db.content_language().await.unwrap().code, "de-DE");
        assert_eq!(
            db.content_language_for(MediaKind::Movie).await.unwrap(),
            "de-DE"
        );
        assert_eq!(
            db.content_language_for(MediaKind::Artist).await.unwrap(),
            "en-US"
        );

        // A code no longer offered reads as English.
        db.meta_set(CONTENT_LANGUAGE_KEY, "xx-XX").await.unwrap();
        assert_eq!(db.content_language().await.unwrap().code, "en-US");
    }
}
