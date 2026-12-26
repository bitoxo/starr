//! Which albums of an artist are called something like a title: a search for
//! an album somebody misses. The title may be one Starr must not keep, so
//! the answer is not cached, and nothing that goes wrong quotes it.

use starr_core::adapters::AdapterError;
use starr_core::catalog::CatalogEntry;
use starr_core::listening::reading;
use uuid::Uuid;

use crate::wire::{self, mbid_text};
use crate::{BROWSE_LIMIT, MusicBrainz, escape_query};

/// The search for release groups of `artist` sharing a word with `title`,
/// or `None` for a title without a word. In lower case, so that no "AND",
/// "OR" or "NOT" is read as a condition.
fn query(artist: Uuid, title: &str) -> Option<String> {
    let title = reading(title);
    title.chars().any(char::is_alphanumeric).then(|| {
        format!(
            "arid:{} AND releasegroup:({})",
            mbid_text(artist),
            escape_query(&title)
        )
    })
}

impl MusicBrainz {
    /// The release groups of `artist`, of every type, whose title shares a
    /// word with `title`, the best fits first: one search, at most 100. The
    /// caller compares the titles.
    pub async fn albums_titled(
        &self,
        artist: Uuid,
        title: &str,
    ) -> Result<Vec<CatalogEntry>, AdapterError> {
        let Some(query) = query(artist, title) else {
            return Ok(Vec::new());
        };
        let query = [
            ("query", query),
            ("limit", BROWSE_LIMIT.to_string()),
            ("fmt", "json".to_owned()),
        ];
        let (found, _): (wire::ReleaseGroupSearchWire, _) = self
            .client
            .get_json_counted_private("ws/2/release-group", &query)
            .await?;
        Ok(found
            .release_groups
            .into_iter()
            .filter_map(|group| group.into_entry(None))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_searched_as_words_of_the_artists_albums() {
        let artist = Uuid::from_u128(1);
        assert_eq!(
            query(artist, "Night AND (Harbour)").unwrap(),
            "arid:00000000-0000-0000-0000-000000000001 AND releasegroup:(night and \\(harbour\\))"
        );
        assert_eq!(query(artist, "!!! ..."), None);
        assert!(query(artist, "静かな港").is_some());
    }
}
