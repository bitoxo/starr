//! Instance-wide settings an admin chooses, kept in `app_meta` (no schema
//! of their own).

use starr_core::audio::AnalysisSetting;
use starr_core::catalog::{
    ContentLanguage, DEFAULT_CONTENT_LANGUAGE, MediaKind, content_language, reads_content_language,
};

use crate::{Database, DbError};

/// `app_meta` key of the instance's content language.
const CONTENT_LANGUAGE_KEY: &str = "content_language";

/// `app_meta` key of an [`AnalysisSetting`] as JSON.
const AUDIO_ANALYSIS_KEY: &str = "audio_analysis";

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

    /// Whether and when tracks are measured; off until an admin turns it on.
    pub async fn analysis_setting(&self) -> Result<AnalysisSetting, DbError> {
        let stored = self.meta_get(AUDIO_ANALYSIS_KEY).await?;
        // One this release cannot read is off, not an error: jobs ask.
        Ok(stored
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub async fn set_analysis_setting(&self, setting: &AnalysisSetting) -> Result<(), DbError> {
        self.meta_set(AUDIO_ANALYSIS_KEY, &serde_json::to_string(setting)?)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_sound_analysis_is_off_until_it_is_turned_on() {
        let db = Database::open_in_memory().await.unwrap();
        let off = AnalysisSetting::default();
        assert_eq!(db.analysis_setting().await.unwrap(), off);
        let on = AnalysisSetting {
            on: true,
            time_zone: Some("Europe/Vienna".into()),
            ..off.clone()
        };
        db.set_analysis_setting(&on).await.unwrap();
        assert_eq!(db.analysis_setting().await.unwrap(), on);

        db.meta_set(AUDIO_ANALYSIS_KEY, "{\"on\":2}").await.unwrap();
        assert_eq!(db.analysis_setting().await.unwrap(), off);
    }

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
