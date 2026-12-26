//! Whether trailers play in the detail view, in `YouTube`'s player: an
//! admin's choice, stored in the database and kept in memory, since every
//! response's Content-Security-Policy depends on it.

use std::sync::atomic::{AtomicBool, Ordering};

use starr_db::{Database, DbError};
use tokio::sync::{Mutex, OnceCell};

/// The stored choice, read once; one web process changes it.
#[derive(Debug, Default)]
pub(crate) struct TrailerPlayer {
    on: OnceCell<AtomicBool>,
    /// Held while it changes, so that memory and database end up with the
    /// same one of two changes at once.
    changing: Mutex<()>,
}

impl TrailerPlayer {
    /// Off while the choice cannot be read; the next call tries again.
    pub(crate) async fn is_on(&self, db: &Database) -> bool {
        let read = || async { db.trailer_player().await.map(AtomicBool::new) };
        match self.on.get_or_try_init(read).await {
            Ok(on) => on.load(Ordering::Relaxed),
            Err(err) => {
                tracing::warn!(error = %err, "cannot read whether trailers play here; they don't");
                false
            }
        }
    }

    pub(crate) async fn set(&self, db: &Database, on: bool) -> Result<(), DbError> {
        let _changing = self.changing.lock().await;
        db.set_trailer_player(on).await?;
        self.on
            .get_or_init(|| async { AtomicBool::new(on) })
            .await
            .store(on, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[tokio::test]
    async fn a_failed_read_is_off_and_is_tried_again() {
        let db = Database::open_in_memory().await.unwrap();
        db.set_trailer_player(true).await.unwrap();
        let trailers = TrailerPlayer::default();
        sqlx::query("ALTER TABLE app_meta RENAME TO away")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(!trailers.is_on(&db).await);
        sqlx::query("ALTER TABLE away RENAME TO app_meta")
            .execute(db.pool())
            .await
            .unwrap();
        assert!(trailers.is_on(&db).await);
    }

    #[tokio::test]
    async fn changes_at_once_leave_memory_and_database_the_same() {
        let db = Database::open_in_memory().await.unwrap();
        let trailers = TrailerPlayer::default();
        for _ in 0..20 {
            let (a, b, _) = tokio::join!(
                trailers.set(&db, true),
                trailers.set(&db, false),
                trailers.is_on(&db),
            );
            a.unwrap();
            b.unwrap();
            assert_eq!(
                trailers.is_on(&db).await,
                db.trailer_player().await.unwrap()
            );
        }
    }
}
