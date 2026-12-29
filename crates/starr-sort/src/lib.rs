//! Turns a folder of delivered audio files into a tagged, named and sorted
//! album in the music folder.
//!
//! [`sort`] does it all for one delivery:
//! 1. read the files ([`child`]: in a process of their own, as nobody has
//!    checked them),
//! 2. find the edition and which file is which track ([`choose`]),
//! 3. plan names, tags and moves ([`plan`]),
//! 4. work on copies, read them back and move them into place ([`run`]).
//!
//! What the files leave open is decided by fixed rules and said in
//! [`Sorted::decisions`]; what they do not allow comes back as a [`Problem`],
//! and the delivery stays as it was. No network and no database.

#![cfg(unix)]

pub mod album;
mod audio;
pub mod child;
pub mod choose;
mod clues;
mod disk;
mod library;
mod names;
mod note;
mod old;
mod plan;
mod relabel;
pub mod report;
mod run;
mod swap;
mod tags;
#[cfg(test)]
mod testing;
mod whole;

pub use child::Tagger;
pub use disk::{Entry, ListError, Listing, list_below};
pub use note::{Corrected, HeldBin, Holds, There, holds};
pub use old::{Kept, WhyKept};
pub use relabel::{Chosen, Offer, Offers, Shelved, offers, relabel};
pub use report::{Problem, Seen, Sorted};
pub use run::{
    Folders, Instead, OWN, Order, Rejected, check, confirm, empty_bin, resume, set_up, sort,
};
pub use swap::{Correction, Refused, Uncorrected, Word, correct};
