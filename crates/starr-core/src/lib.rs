//! Starr domain core.
//!
//! This crate holds domain types and the contracts other modules implement
//! (adapters, jobs). It must stay free of IO: no database, no HTTP, no
//! filesystem. Infrastructure crates depend on `starr-core`, never the reverse.

pub mod accounts;
pub mod adapters;
pub mod album_match;
pub mod album_notes;
pub mod announcements;
pub mod audio;
pub mod auth;
pub mod catalog;
pub mod categories;
pub mod editions;
pub mod follows;
pub mod heard_artists;
pub mod inventory;
pub mod jobs;
pub mod journey;
pub mod language;
pub mod libraries;
pub mod library;
pub mod listening;
pub mod matching;
pub mod members;
pub mod missing;
pub mod notifications;
pub mod playlists;
pub mod plays;
pub mod provisioning;
pub mod quotas;
pub mod requests;
pub mod scan;
pub mod service_report;
pub mod sorting;
pub mod source;
pub mod station;
pub mod system;
pub mod tracks;
pub mod turns;

/// Human-readable application name.
pub const APP_NAME: &str = "Starr";

/// Application version, taken from the workspace version at compile time.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
