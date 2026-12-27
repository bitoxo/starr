//! Instance-wide settings an admin chooses, kept in `app_meta` (no schema
//! of their own).

use starr_core::audio::AnalysisSetting;
use starr_core::catalog::{
    ContentLanguage, DEFAULT_CONTENT_LANGUAGE, MediaKind, content_language, reads_content_language,
};

use starr_core::turns::WishedQuality;

use crate::{Database, DbError};

/// `app_meta` key of the instance's content language.
const CONTENT_LANGUAGE_KEY: &str = "content_language";

/// `app_meta` key: whether trailers play in the detail view.
const TRAILER_PLAYER_KEY: &str = "trailer_player";

/// What [`TRAILER_PLAYER_KEY`] holds while it is on.
const TRAILER_PLAYER_ON: &str = "on";

/// `app_meta` key of an [`AnalysisSetting`] as JSON.
const AUDIO_ANALYSIS_KEY: &str = "audio_analysis";

/// `app_meta` key: an admin dismissed the hint that there is a sound
/// analysis.
const ANALYSIS_HINT_DISMISSED_KEY: &str = "audio_analysis_hint_dismissed";

/// `app_meta` key of the [`WishedQuality`] of music.
const MUSIC_QUALITY_KEY: &str = "music_quality";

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

    /// Whether trailers play in the detail view, in `YouTube`'s player.
    /// Off until an admin turns it on; anything unreadable is off too.
    pub async fn trailer_player(&self) -> Result<bool, DbError> {
        let stored = self.meta_get(TRAILER_PLAYER_KEY).await?;
        Ok(stored.as_deref() == Some(TRAILER_PLAYER_ON))
    }

    pub async fn set_trailer_player(&self, on: bool) -> Result<(), DbError> {
        let value = if on { TRAILER_PLAYER_ON } else { "off" };
        self.meta_set(TRAILER_PLAYER_KEY, value).await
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

    /// In which quality the services an admin runs shall get music.
    pub async fn music_quality(&self) -> Result<WishedQuality, DbError> {
        let stored = self.meta_get(MUSIC_QUALITY_KEY).await?;
        Ok(stored
            .as_deref()
            .and_then(WishedQuality::parse)
            .unwrap_or_default())
    }

    pub async fn set_music_quality(&self, quality: WishedQuality) -> Result<(), DbError> {
        self.meta_set(MUSIC_QUALITY_KEY, quality.as_str()).await
    }

    /// Whether an admin dismissed the hint that there is a sound analysis;
    /// it counts for all of them.
    pub async fn analysis_hint_dismissed(&self) -> Result<bool, DbError> {
        Ok(self.meta_get(ANALYSIS_HINT_DISMISSED_KEY).await?.is_some())
    }

    pub async fn dismiss_analysis_hint(&self) -> Result<(), DbError> {
        self.meta_set(ANALYSIS_HINT_DISMISSED_KEY, "1").await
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
    async fn music_is_wanted_in_the_best_quality_until_an_admin_chooses() {
        let db = Database::open_in_memory().await.unwrap();
        assert_eq!(db.music_quality().await.unwrap(), WishedQuality::Best);
        for wished in [WishedQuality::Compact, WishedQuality::Lossless] {
            db.set_music_quality(wished).await.unwrap();
            assert_eq!(db.music_quality().await.unwrap(), wished);
        }
        db.meta_set(MUSIC_QUALITY_KEY, "newer").await.unwrap();
        assert_eq!(db.music_quality().await.unwrap(), WishedQuality::Best);
    }

    #[tokio::test]
    async fn trailers_play_here_only_once_it_is_turned_on() {
        let db = Database::open_in_memory().await.unwrap();
        assert!(!db.trailer_player().await.unwrap());
        for on in [true, false, true] {
            db.set_trailer_player(on).await.unwrap();
            assert_eq!(db.trailer_player().await.unwrap(), on);
        }
        for unreadable in ["", "1", "ON"] {
            db.meta_set(TRAILER_PLAYER_KEY, unreadable).await.unwrap();
            assert!(!db.trailer_player().await.unwrap(), "{unreadable}");
        }
    }

    #[tokio::test]
    async fn the_hint_at_the_sound_analysis_is_dismissed_for_good() {
        let db = Database::open_in_memory().await.unwrap();
        assert!(!db.analysis_hint_dismissed().await.unwrap());
        for _ in 0..2 {
            db.dismiss_analysis_hint().await.unwrap();
            assert!(db.analysis_hint_dismissed().await.unwrap());
        }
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
