# Recorded Audiobookshelf 2.38.0 responses

Read-only requests against a disposable Audiobookshelf 2.38.0 container
(`ghcr.io/advplyr/audiobookshelf:2.38.0`), recorded 2026-12-07 and removed
afterwards. It was set up headless (`POST /init`) with placeholder content
only: a podcast library with two podcast folders and a book library with three
book folders, each holding a few seconds of generated silent audio and, for
some, a hand-written `metadata.json` with made-up IDs (iTunes ID
`1000000001`, ASIN `B000000001`, ISBN-13 `9780000000002`, ISBN-10
`0-000-00000-0`). The second podcast's feed URL was set to a made-up
`HTTPS://Feeds.Example.com/placeholder-two/` through the API. No third-party
feed or content was used.

**Redacted.** Every `token` field (user objects carry the user's
non-expiring legacy token) was replaced by `<redacted>` when recording.
IDs, timestamps and everything else are as recorded.

Requests with the API key of a dedicated `admin` user (`starr`) unless noted:

| File | Request |
| --- | --- |
| `status_before_init.json` | `GET /status` without credentials before `POST /init` |
| `status.json` | `GET /status` without credentials |
| `me_admin.json` | `GET /api/me`: the key's admin user with every right |
| `me_restricted_admin.json` | `GET /api/me` with the key of an admin without `accessAllLibraries`, `accessAllTags`, `accessExplicitContent` (one library allowed) |
| `me_user.json` | `GET /api/me` with the key of a `user` |
| `me_bad_key.json` | `GET /api/me` with a wrong key: HTTP 401, body `Unauthorized` |
| `libraries.json` | `GET /api/libraries` |
| `items_podcasts_page0.json`, `items_podcasts_page1.json` | `GET /api/libraries/<podcasts>/items?limit=2&page=0` and `page=1` (two items, total 2) |
| `items_podcasts_past_end.json` | the same with `page=5`: empty `results`, same `total` |
| `items_books_page0.json`, `items_books_page1.json`, `items_books_past_end.json` | the same for the book library (three items) |
| `items_unknown_library.json` | items of an unknown library ID: HTTP 404, body `Library not found` |

User listings were recorded on 2026-12-07 from a second disposable container
of the same image (so their library IDs differ from `libraries.json`), set up
headless with an empty podcast and book library and placeholder users only:
`root`, the key's admin `starr` (every right), a second admin `operator`,
users `ALICE`, `Bob` and `bob` (case variants), a guest `guest-listener`, an
inactive user `carol` and a user `dave` limited to the podcast library. All
passwords were random and never stored.

| File | Request |
| --- | --- |
| `users.json` | `GET /api/users`: an object `{users: [...]}`, every user with its legacy `token` (redacted) |
| `user_dave.json` | `GET /api/users/<dave>` |
| `user_unknown.json` | `GET /api/users/<unknown ID>`: HTTP 404, body `Not Found` |
| `me_starr.json` | `GET /api/me` with the key of `starr`, the same container as `users.json` |

Files holding a non-JSON answer are wrapped as `{"status", "body"}`.

Write answers (`writes/`) were recorded on 2026-12-08 from a third disposable
container of the same image, removed afterwards, set up headless with three
empty libraries (`Podcasts`, `Audiobooks`, `Kids`; `libraries_accounts.json`)
and only placeholder users: `root`, the key's admin `starr` (every right),
`alice`, `ALICE` and `dora`. All passwords were random and never stored;
every `token` is redacted as above.

| File | Request |
| --- | --- |
| `libraries_accounts.json`, `me_starr_accounts.json` | `GET /api/libraries`, `GET /api/me` |
| `create_alice.json` | `POST /api/users {username, password, type: "user", isActive: false, permissions: {accessAllLibraries: false, librariesAccessible: [<podcasts>]}}` |
| `user_alice_created.json` | `GET /api/users/<alice>` right after |
| `patch_alice_activate.json` | `PATCH {isActive: true}` |
| `patch_alice_libraries_top_level.json` | `PATCH {librariesAccessible: [...]}` outside `permissions`: 200, nothing changed |
| `patch_alice_libraries.json` | `PATCH {permissions: {accessAllLibraries: false, librariesAccessible: [<podcasts>, <audiobooks>]}}` |
| `patch_alice_unknown_library.json` | the same with an unknown library ID: accepted |
| `patch_alice_empty_password.json` | `PATCH {password: ""}`: 200, the old password still logs in |
| `patch_alice_password.json` | `PATCH {password}` |
| `patch_alice_suspend.json` | `PATCH {isActive: false}` |
| `patch_alice_is_locked.json` | `PATCH {isLocked: true}`: 200, `isLocked` stays false |
| `user_dora_locked.json` | `GET /api/users/<dora>` after setting `isLocked` in the database |
| `create_case_variant.json` | `POST /api/users` for `ALICE` while `alice` exists: created |
| `create_name_taken.json` | `POST /api/users` for `alice` again: HTTP 400 |
| `users_after_create.json` | `GET /api/users` |
| `patch_root.json`, `delete_root.json` | `PATCH`/`DELETE` root with the admin key: HTTP 403 |
| `delete_self.json` | `DELETE` the key's own user: HTTP 400 |
| `patch_unknown.json`, `delete_unknown.json` | unknown ID: HTTP 404 |
| `delete_case_variant.json`, `delete_alice.json` | `DELETE /api/users/<id>` |
| `user_alice_deleted.json` | `GET` after the delete: HTTP 404 |
