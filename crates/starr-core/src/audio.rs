//! Reading the original file of a music track from the server that holds it
//! ([`AudioSource`]), so that Starr can measure how it sounds.

use std::future::Future;

use crate::adapters::AdapterError;

/// Hands out the file of a track as it lies on the server: never transcoded,
/// and not counted as a play. Reads only.
///
/// Nothing a source returns as an error names the track, its artist or its
/// path.
pub trait AudioSource: Send + Sync {
    /// A file on its way. Dropping it ends the transfer.
    type Transfer: Send;

    /// Asks for the file of the track with the server's ID `remote_id`.
    fn audio(
        &self,
        remote_id: &str,
    ) -> impl Future<Output = Result<Self::Transfer, AdapterError>> + Send;

    /// The next piece, a few kilobytes; `None` once the whole file arrived.
    /// A transfer that breaks off is an error, never an early end.
    fn next(
        transfer: &mut Self::Transfer,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, AdapterError>> + Send;
}
