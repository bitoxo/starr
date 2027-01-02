//! HTTP API under `/api`. Every handler is annotated with `#[utoipa::path]` so
//! the `OpenAPI` document (and the generated TypeScript types) stay in sync.

mod account_writes;
mod accounts;
mod acquisition;
mod acquisition_services;
mod admins;
mod album_matches;
mod album_notes;
mod album_notes_admin;
mod album_questions;
mod announcements;
mod artist_pictures;
mod attention;
mod audio_analysis;
mod auth;
mod catalog;
mod categories;
mod chart_filter;
pub(crate) use chart_filter::ChartKinds;
pub(crate) mod common;
mod corrections;
mod decisions;
mod discover;
pub mod error;
mod follows;
pub(crate) mod images;
mod invitations;
mod jobs;
mod journey;
mod leaving;
mod libraries;
mod library_scans;
mod login_art;
pub(crate) use login_art::LoginArtMemo;
mod me;
mod members;
mod music;
mod my_heard_artists;
mod my_listening;
mod my_mix_statements;
mod my_mixes;
mod my_play_export;
pub(crate) use my_play_export::RunningExports;
mod my_play_import;
pub(crate) use my_play_import::PlayImports;
mod my_play_servers;
pub(crate) use my_play_servers::PlayLoginLimits;
mod my_plays;
mod my_services;
mod notifications;
mod other_editions;
mod password_tokens;
mod podcasts;
pub(crate) mod privacy;
pub(crate) mod private_catalog;
pub(crate) mod private_follows;
pub(crate) mod private_requests;
mod requests;
mod runs;
mod service_accounts;
mod services;
mod setup;
mod similar_artists;
mod songs;
mod sorting;
mod sorting_answers;
mod source_move;
mod stations;
mod system;
mod title_facts;
mod totp;
mod watched_artists;
mod wishlist;
mod writes;

use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::AppState;

#[derive(OpenApi)]
#[openapi(
    info(title = "Starr API"),
    tags(
        (name = "system", description = "Health and status"),
        (name = "setup", description = "First-run setup"),
        (name = "auth", description = "Login, logout and the current account"),
        (name = "runs", description = "Background job runs"),
        (name = "jobs", description = "Background jobs"),
        (name = "members", description = "Member administration"),
        (name = "invitations", description = "Invitation links"),
        (name = "me", description = "The logged-in member's profile and sessions"),
        (name = "admins", description = "Admin accounts"),
        (name = "services", description = "Connected services (Radarr, …)"),
        (name = "images", description = "Posters and backdrops, proxied and cached by Starr"),
        (name = "categories", description = "Categories, their service roles and settings"),
        (name = "catalog", description = "Catalog reference data and previews; source lists"),
        (name = "requests", description = "Requests, approvals and acquisitions"),
        (name = "acquisition", description = "EXPERIMENTAL. For the services you run: read the approved albums they have and report how far they are, each with its own key; and these services for admins"),
        (name = "album notes", description = "Albums members miss that MusicBrainz does not have yet"),
        (name = "admin", description = "What needs an admin: the Inbox's attention model"),
        (name = "discover", description = "Browsing, search and title details for members"),
        (name = "notifications", description = "Notification streams, preferences and channels"),
        (name = "announcements", description = "What admins tell members: sending, taking back, and the strip on member pages"),
        (name = "follows", description = "A member's follows of series (new seasons), artists and labels (new releases)"),
        (name = "accounts", description = "Accounts in consume services (Jellyfin, Emby): inventory, adoption, the account plan and account writes (plan only until an admin switches an instance live)"),
        (name = "libraries", description = "Libraries of consume services and which category they belong to"),
        (name = "private", description = "The private category's own area: lanes, search, pages, scene requests and performer or studio follows, only through the privacy gate"),
    )
)]
struct ApiDoc;

/// All API routes plus their `OpenAPI` description. Handler paths are written
/// in full (`/api/v1/...`) in their `#[utoipa::path]` attributes.
pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .routes(routes!(system::health))
        .routes(routes!(system::status))
        .routes(routes!(setup::state))
        .routes(routes!(setup::create_admin))
        .routes(routes!(auth::login))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::login_totp))
        .routes(routes!(auth::me))
        .routes(routes!(auth::put_linked_member))
        .routes(routes!(auth::switch))
        .routes(routes!(auth::elevate))
        .routes(routes!(privacy::set_private_unlock))
        .routes(routes!(totp::totp_status))
        .routes(routes!(totp::enroll))
        .routes(routes!(totp::confirm))
        .routes(routes!(totp::disable))
        .routes(routes!(totp::regenerate_recovery_codes))
        .routes(routes!(runs::list_runs))
        .routes(routes!(runs::get_run))
        .routes(routes!(jobs::trigger_job))
        .routes(routes!(members::list_members, members::create_member))
        .routes(routes!(members::get_member, members::delete_member))
        .routes(routes!(members::suspend_member))
        .routes(routes!(members::reactivate_member))
        .routes(routes!(members::reset_password))
        .routes(routes!(members::restore_member))
        .routes(routes!(members::put_entitlements))
        .routes(routes!(members::set_member_quota))
        .routes(routes!(
            invitations::list_invitations,
            invitations::create_invitation
        ))
        .routes(routes!(invitations::revoke_invitation))
        .routes(routes!(invitations::preview_invitation))
        .routes(routes!(invitations::accept_invitation))
        .routes(routes!(me::get_profile, me::update_profile))
        .routes(routes!(me::dismiss_welcome))
        .routes(routes!(me::change_password))
        .routes(routes!(me::get_quotas))
        .routes(routes!(me::get_apps))
        .routes(routes!(me::list_sessions, me::revoke_all_sessions))
        .routes(routes!(me::revoke_session))
        .routes(routes!(my_services::get_my_services))
        .routes(routes!(my_services::activate))
        .routes(routes!(my_services::use_starr_password))
        .merge(service_routes())
        .routes(routes!(images::image))
        .routes(routes!(categories::list_categories))
        .routes(routes!(categories::update_category))
        .routes(routes!(categories::add_role))
        .routes(routes!(categories::remove_role))
        .routes(routes!(categories::set_default_catalog))
        .routes(routes!(categories::preview_source_switch))
        .routes(routes!(categories::set_source))
        .routes(routes!(categories::choose_wishlist))
        .routes(routes!(
            source_move::get_source_move,
            source_move::move_open
        ))
        .routes(routes!(categories::set_relevance))
        .routes(routes!(categories::set_follow_cap))
        .routes(routes!(categories::set_category_quota))
        .routes(routes!(categories::set_source_settings))
        .routes(routes!(categories::set_role_libraries))
        .routes(routes!(
            requests::list_my_requests,
            requests::create_request
        ))
        .routes(routes!(requests::withdraw_request))
        .routes(routes!(requests::cancel_request))
        .routes(routes!(requests::set_request_hidden))
        .routes(routes!(requests::request_status))
        .routes(routes!(requests::list_approvals))
        .routes(routes!(requests::approve_requests))
        .routes(routes!(requests::undo_approvals))
        .routes(routes!(requests::reject_requests))
        .routes(routes!(attention::admin_attention))
        .routes(routes!(requests::revoke_requests))
        .merge(all_request_routes())
        .routes(routes!(requests::list_acquisitions))
        .routes(routes!(requests::list_unlisted_albums))
        .merge(waiting_album_routes())
        .merge(own_service_routes())
        .routes(routes!(requests::retry_acquisition))
        .merge(corrections::routes())
        .merge(other_editions::routes())
        .merge(album_note_routes())
        .routes(routes!(follows::list_follows, follows::create_follow))
        .routes(routes!(follows::delete_follow))
        .merge(my_plays_routes())
        .merge(admin_routes())
        .merge(catalog_routes())
        .merge(notification_routes())
        .merge(announcement_routes())
        .merge(account_routes())
        .merge(discover_routes())
        .merge(sign_in_page_routes())
        .merge(private_routes())
}

/// What all members requested, for admins.
fn all_request_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(requests::list_requests))
        .routes(routes!(requests::list_request_titles))
        .routes(routes!(requests::get_request))
}

/// The services the admin runs, for them and for the admin.
fn own_service_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .merge(acquisition::routes())
        .merge(acquisition_services::routes())
        .merge(sorting::routes())
        .merge(sorting_answers::routes())
}

/// The member's own music plays and the mixes made of them (`me`).
fn my_plays_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(my_plays::get_my_plays, my_plays::delete_my_plays))
        .routes(routes!(my_listening::get_listening_summary))
        .routes(routes!(my_listening::get_top_plays))
        .routes(routes!(my_heard_artists::list_heard_artists))
        .routes(routes!(my_heard_artists::match_heard_artists))
        .routes(routes!(my_heard_artists::pick_heard_artist))
        .routes(routes!(my_heard_artists::follow_heard_artists))
        .routes(routes!(
            my_mixes::get_my_mixes,
            my_mixes::turn_mixes_on,
            my_mixes::set_mix_time_zone,
            my_mixes::turn_mixes_off
        ))
        .routes(routes!(my_mixes::set_mix))
        .routes(routes!(my_mixes::keep_mix_edition))
        .routes(routes!(
            my_mix_statements::list_mix_statements,
            my_mix_statements::state_about_artist
        ))
        .routes(routes!(my_mix_statements::take_back_mix_statement))
        .routes(routes!(my_mixes::get_mix_cover))
        .routes(routes!(my_mixes::get_mix_tracks))
        .routes(routes!(
            my_play_import::get_play_import,
            my_play_import::upload_play_import,
            my_play_import::end_play_import
        ))
        .routes(routes!(my_play_import::confirm_play_import))
        .routes(routes!(my_play_export::export_my_plays))
        .routes(routes!(
            my_play_servers::list_play_servers,
            my_play_servers::import_from_server
        ))
        .routes(routes!(
            my_plays::create_play_token,
            my_plays::revoke_play_token
        ))
        .routes(routes!(
            my_plays::set_spotify_request,
            my_plays::clear_spotify_request
        ))
}

/// Catalog reference data, previews, the content language and the trailer
/// player; source lists.
fn catalog_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(catalog::catalog_reference))
        .routes(routes!(catalog::catalog_providers))
        .routes(routes!(catalog::catalog_preview))
        .routes(routes!(catalog::search_artists))
        .routes(routes!(
            catalog::get_content_language,
            catalog::set_content_language
        ))
        .routes(routes!(
            catalog::get_trailer_player,
            catalog::set_trailer_player
        ))
        .routes(routes!(catalog::get_source_lists))
        .routes(routes!(catalog::refresh_source_lists))
}

/// Admin accounts and the signed-in admin's own sessions and password.
fn admin_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(admins::list_admins, admins::create_admin_account))
        .routes(routes!(admins::suspend_admin))
        .routes(routes!(admins::reactivate_admin))
        .routes(routes!(admins::remove_admin))
        .routes(routes!(admins::update_own_settings))
        .routes(routes!(admins::list_own_sessions))
        .routes(routes!(admins::revoke_own_session))
        .routes(routes!(admins::change_own_password))
}

/// Public routes of the sign-in pages: set-password links and the login
/// page's poster art.
fn sign_in_page_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            password_tokens::check_password_token,
            password_tokens::use_password_token
        ))
        .routes(routes!(login_art::login_art))
        .routes(routes!(login_art::login_art_image))
}

/// Discover, search and title details for members (`discover`).
fn discover_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(discover::discover_categories))
        .routes(routes!(discover::discover_highlights))
        .routes(routes!(discover::discover_list))
        .routes(routes!(discover::search))
        .routes(routes!(songs::search_songs))
        .routes(routes!(discover::title_details))
        .routes(routes!(discover::season_episodes))
        .routes(routes!(music::artist_details))
        .routes(routes!(similar_artists::similar_artists))
        .routes(routes!(music::album_details))
        .routes(routes!(music::label_details))
        .routes(routes!(podcasts::podcast_details))
}

/// The private category's own area (`private`).
fn private_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(private_catalog::private_area))
        .routes(routes!(private_catalog::private_lane))
        .routes(routes!(private_catalog::private_search))
        .routes(routes!(private_catalog::private_scene))
        .routes(routes!(private_catalog::private_performer))
        .routes(routes!(private_catalog::private_studio))
        .routes(routes!(
            private_requests::create_private_requests,
            private_requests::list_private_requests
        ))
        .routes(routes!(
            private_follows::list_private_follows,
            private_follows::create_private_follow
        ))
        .routes(routes!(private_follows::restore_private_follow))
}

/// Albums that wait for a music server, and what may be them there.
fn waiting_album_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(wishlist::list_wishlist))
        .routes(routes!(wishlist::mark_arrived, wishlist::unmark_arrived))
        .routes(routes!(album_matches::confirm_album_match))
        .routes(routes!(
            album_matches::refuse_album_match,
            album_matches::unrefuse_album_match
        ))
}

/// Albums members miss that `MusicBrainz` does not have yet.
fn album_note_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            album_notes::list_my_album_notes,
            album_notes::note_album
        ))
        .routes(routes!(album_notes::similar_albums))
        .routes(routes!(album_notes::note_artists))
        .routes(routes!(album_notes::withdraw_album_note))
        .routes(routes!(album_notes_admin::list_album_notes))
        .routes(routes!(album_notes_admin::correct_album_note))
        .routes(routes!(album_notes_admin::join_album_notes))
        .routes(routes!(album_notes_admin::close_album_note))
        .routes(routes!(album_notes_admin::match_album_note))
        .routes(routes!(album_notes_admin::refuse_suggested_album))
        .routes(routes!(album_notes_admin::reopen_album_note))
}

/// Connected services and what reads all of a music server (`services`).
fn service_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(services::list_service_types))
        .routes(routes!(services::list_services, services::create_service))
        .routes(routes!(
            services::get_service,
            services::update_service,
            services::delete_service
        ))
        .routes(routes!(services::preview_removal))
        .routes(routes!(services::check_service))
        .routes(routes!(services::discard_candidate))
        .routes(routes!(services::set_writes_paused))
        .routes(routes!(library_scans::set_library_scans))
        .routes(routes!(library_scans::check_library))
        .routes(routes!(services::held))
        .routes(routes!(watched_artists::list_watched_artists))
        .routes(routes!(watched_artists::refresh_watched_artists))
        .routes(routes!(watched_artists::follow_watched_artists))
        .routes(routes!(watched_artists::settle_watched_artists))
        .routes(routes!(leaving::get_leaving_lidarr))
        .routes(routes!(
            audio_analysis::get_audio_analysis,
            audio_analysis::set_audio_analysis
        ))
        .routes(routes!(audio_analysis::dismiss_audio_analysis_hint))
}

/// Accounts in consume services, adoption, the account plan and libraries
/// (`accounts`, `libraries`).
fn account_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(accounts::list_accounts))
        .routes(routes!(accounts::set_ignored))
        .routes(routes!(service_accounts::account_matrix))
        .routes(routes!(service_accounts::decide_service_account))
        .routes(routes!(service_accounts::confirm_suggestions))
        .routes(routes!(service_accounts::service_account_plan))
        .routes(routes!(service_accounts::member_account_plan))
        .routes(routes!(account_writes::confirm_plan))
        .routes(routes!(account_writes::pause_writes))
        .routes(routes!(account_writes::attention))
        .routes(routes!(libraries::list_service_libraries))
        .routes(routes!(libraries::set_library_ignored))
        .routes(routes!(libraries::list_unmapped_libraries))
        .routes(routes!(libraries::member_libraries))
}

/// What admins tell members (`announcements`).
fn announcement_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            announcements::list_announcements,
            announcements::send_announcement
        ))
        .routes(routes!(announcements::announcement_reach))
        .routes(routes!(announcements::take_back_announcement))
        .routes(routes!(announcements::current_announcement))
        .routes(routes!(announcements::dismiss_announcement))
}

/// Streams, preferences and channels (`notifications`).
fn notification_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(notifications::list_my_notifications))
        .routes(routes!(notifications::mark_my_notifications_read))
        .routes(routes!(
            notifications::get_notification_preferences,
            notifications::put_notification_preferences
        ))
        .routes(routes!(notifications::list_admin_notifications))
        .routes(routes!(notifications::mark_admin_notifications_read))
        .routes(routes!(
            notifications::list_channels,
            notifications::create_channel
        ))
        .routes(routes!(
            notifications::update_channel,
            notifications::delete_channel
        ))
        .routes(routes!(notifications::test_channel))
}
