#!/usr/bin/env bash
# Rollback compatibility check: the previous release image must still serve
# login on a database migrated by the current build.
#
# 1. Starts the current build on a fresh data dir, completes setup through the
#    API and creates an admin, a member with a password whose music server
#    sent a play, an invitation (with an
#    artist to follow), podcasts
#    switched on (granted to the member; audiobooks preset in the invitation),
#    MusicBrainz and Deezer (unreachable) as music catalogs with two Deezer
#    mappings (written into the database, see below),
#    and a Lidarr (unreachable, nothing is contacted) as the music source, a
#    Navidrome (unreachable, a login credential) as its consume service, then
#    the wishlist (a source type releases before 0.17.0 do not know) as the
#    music source instead, with an album on it, a key and a report of a
#    service the admin runs, and one marked as arrived by hand, a
#    Whisparr (unreachable) as the adult source, the podcast directory
#    (unreachable) as the podcasts catalog with a country, an Audiobookshelf
#    (unreachable) as the podcasts source and, written straight into the
#    database after the current build stopped, that source's library and
#    folder, a waiting import of the member's past plays from the Navidrome,
#    two tracks of the Navidrome, one matched to the play and measured, the
#    sound analysis on with a job queued,
#    the member's mixes turned on, one of them built and its playlist noted,
#    then shortened because of an artist they want in none, one of a kind
#    releases before 0.17.0 do not know,
#    an artist of their plays matched and the search for more under way,
#    another edition of it kept, still to be written,
#    a request to Spotify with its reminder (a notification kind and an email
#    choice releases before 0.13.0 do not know), an outage the admins were
#    told about and an announcement to the member (kinds releases before
#    0.17.0 do not know),
#    three albums the member noted as missing: one looked for, with a
#    suggestion, one from a Deezer page, one that became their request,
#    adult scene requests (one waiting, one approved with its
#    acquisition) and a podcast keyed by its iTunes id and feed hash with the
#    member's available request for it (neutral placeholders only).
# 2. Starts the previous release image on that data dir.
# 3. Fatal: container healthy, health endpoint, admin and member login,
#    /api/v1/auth/me, the category list with the music source and the
#    adult source (and the podcasts source among the categories), members, invitations and the member's profile keeping
#    what the previous release knows while podcasts are on and granted and
#    audiobooks preset, the request lists with the adult scene requests
#    and the podcast request present, the album marked by hand still
#    available after a sync, and the member's notifications and
#    email choices keeping `request_available` beside the Spotify reminder,
#    their mixes keeping "On repeat" beside the unknown kind,
#    and the admins' ones `acquisition_failed` beside the outage.
#    Non-fatal: a few list endpoints, printed as a summary.
#
# Environment:
#   STARR_BIN       current binary (default: `cargo build -p starr-server`,
#                   then the binary where Cargo put it, which follows
#                   CARGO_TARGET_DIR)
#   ROLLBACK_IMAGE  image to roll back to (default: ghcr.io/bitoxo/starr:<x.y.z>
#                   of the newest v* tag before HEAD that is not a
#                   pre-release such as v0.17.0-beta.1)
#   ROLLBACK_PORT   host port for both runs (default 7989)
#
# Needs docker, curl, jq and python3 (its sqlite3 module). The ghcr package is private: `docker login ghcr.io`
# first. An image this script pulled is removed again at the end.

set -euo pipefail

port=${ROLLBACK_PORT:-7989}
origin="http://localhost:$port"
base="$origin/api/v1"
admin_user=rollback-admin
admin_pass=rollback-admin-password
member_user=rollback-member
member_pass=rollback-member-password

repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/starr-rollback.XXXXXX")
data="$work/config"
mkdir -p "$data"
container="starr-rollback-$$"
server_pid=
pulled_image=

log() { printf '\n==> %s\n' "$*"; }
fail() {
  printf '\nFAIL: %s\n' "$*" >&2
  exit 1
}

cleanup() {
  local status=$?
  if [ -n "$server_pid" ] && kill -0 "$server_pid" 2>/dev/null; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
  if docker container inspect "$container" >/dev/null 2>&1; then
    if [ "$status" -ne 0 ]; then
      log "previous release log"
      docker logs "$container" 2>&1 | tail -n 50 || true
    fi
    docker rm -f "$container" >/dev/null 2>&1 || true
  fi
  if [ -n "$pulled_image" ]; then
    docker rmi "$pulled_image" >/dev/null 2>&1 || true
  fi
  if [ "$status" -ne 0 ] && [ -f "$work/current.log" ]; then
    log "current build log"
    tail -n 50 "$work/current.log" || true
  fi
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT

# curl wrapper: prints the HTTP status, writes the body to $work/body.
# Mutating requests carry the Origin header the CSRF check expects.
req() {
  local method=$1 path=$2 jar=$3 body=${4:-}
  local args=(-sS -o "$work/body" -w '%{http_code}' -X "$method"
    -b "$jar" -c "$jar" -H "Origin: $origin")
  if [ -n "$body" ]; then
    args+=(-H 'Content-Type: application/json' --data "$body")
  fi
  curl "${args[@]}" "$base$path" || echo 000
}

expect() {
  local want=$1 got=$2 what=$3
  [ "$got" = "$want" ] || fail "$what: expected HTTP $want, got $got: $(head -c 500 "$work/body")"
}

wait_healthy() {
  local i
  for i in $(seq 1 60); do
    if curl -fsS "$base/health" >/dev/null 2>&1; then return 0; fi
    sleep 1
  done
  return 1
}

# --- what to compare -------------------------------------------------------

image=${ROLLBACK_IMAGE:-}
if [ -z "$image" ]; then
  # The newest release tag strictly before HEAD, so a tagged HEAD compares
  # against the release before it. Pre-releases (a hyphen in the tag) do not
  # count: the way back leads to the last final release. With none in this history
  # (the first commit, or a fresh clone without tags) there is nothing to
  # roll back to: skip instead of failing.
  if ! prev_tag=$(git -C "$repo" describe --tags --abbrev=0 --match 'v*' --exclude '*-*' HEAD^ 2>/dev/null); then
    echo "skip: no final release before HEAD in this history, nothing to roll back to"
    echo "      (missing tags? git fetch --tags; or set ROLLBACK_IMAGE=<image>)"
    exit 0
  fi
  image="ghcr.io/bitoxo/starr:${prev_tag#v}"
fi

if [ -z "${STARR_BIN:-}" ]; then
  log "building the current binary"
  # Where Cargo put it, as Cargo says: CARGO_TARGET_DIR (also a relative one),
  # its config or a build target decide, not this checkout's target/, which
  # may hold an older build.
  STARR_BIN=$(cd "$repo" &&
    cargo build -q -p starr-server --locked --message-format=json-render-diagnostics |
    jq -r 'select(.reason == "compiler-artifact" and .target.name == "starr"
      and .executable != null) | .executable') || fail "building the current binary failed"
fi
[ -x "$STARR_BIN" ] || fail "no executable at STARR_BIN=$STARR_BIN"

if ! docker image inspect "$image" >/dev/null 2>&1; then
  log "pulling $image"
  docker pull -q "$image" >/dev/null || fail "cannot pull $image (logged in to ghcr.io?)"
  pulled_image=$image
fi
echo "current:  $("$STARR_BIN" --version)"
echo "previous: $image"

# --- 1. current build: set up and fill a fresh database --------------------

log "starting the current build on a fresh data dir"
STARR_DATA_DIR="$data" STARR_BIND=127.0.0.1 STARR_PORT="$port" \
  STARR_PUBLIC_URL="$origin" STARR_LOG=info \
  "$STARR_BIN" >"$work/current.log" 2>&1 &
server_pid=$!
wait_healthy || fail "current build did not become healthy"

token=$(sed -n 's/.*SETUP TOKEN: *\([^ ]*\).*/\1/p' "$work/current.log" | head -n 1)
[ -n "$token" ] || fail "no setup token in the current build's log"

admin_jar="$work/admin.jar"
status=$(req POST /setup/admin "$admin_jar" \
  "$(jq -nc --arg t "$token" --arg u "$admin_user" --arg p "$admin_pass" \
    '{token: $t, username: $u, password: $p}')")
expect 201 "$status" "setup admin"
echo "admin created"

status=$(req POST /members "$admin_jar" \
  "$(jq -nc --arg u "$member_user" '{username: $u, email: ($u + "@example.com"),
    entitlements: [{category: "movies", enabled: true, requestMode: "auto"},
                   {category: "series", enabled: true, requestMode: "approval"},
                   {category: "podcasts", enabled: true, requestMode: "approval"}]}')")
expect 201 "$status" "create member"
link=$(jq -r '.setPasswordLink.url' "$work/body")
member_token=${link##*/}

member_jar="$work/member.jar"
status=$(req POST "/password-tokens/$member_token" "$member_jar" \
  "$(jq -nc --arg p "$member_pass" '{password: $p}')")
expect 200 "$status" "set member password"
echo "member created and password set"

# A music play received for the member: tables older releases do not know.
status=$(req POST /me/plays/token "$member_jar")
expect 201 "$status" "turn receiving plays on"
play_token=$(jq -r '.token' "$work/body")
status=$(curl -sS -o "$work/body" -w '%{http_code}' -H "Authorization: Token $play_token" \
  --data "$(jq -nc '{listen_type: "single", payload: [{listened_at: (now | floor),
    track_metadata: {artist_name: "Placeholder Artist", track_name: "Placeholder Song"}}]}')" \
  "$origin/listenbrainz/1/submit-listens" || echo 000)
expect 200 "$status" "receive a play"
echo "play received"

status=$(req POST /invitations "$admin_jar" \
  '{"entitlements": [{"category": "music", "enabled": true, "requestMode": "approval"},
                     {"category": "audiobooks", "enabled": true, "requestMode": "approval"}],
    "artists": [{"id": "0f0e0d0c-0b0a-4908-8706-050403020100"}]}')
expect 201 "$status" "create invitation"
echo "invitation created"

# Podcasts switched on: a category row older releases do not know, granted to
# the member above (the invitation presets audiobooks).
status=$(req PATCH /categories/podcasts "$admin_jar" '{"enabled": true}')
expect 200 "$status" "switch podcasts on"
echo "podcasts switched on"

# A music source: older releases must still list every category with it.
# The URL points nowhere; its check simply fails.
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "lidarr", "name": "Rollback Lidarr", "baseUrl": "http://127.0.0.1:9", "apiKey": "rollback-lidarr-key-0123456789"}')
expect 202 "$status" "create Lidarr"
lidarr_id=$(jq -r '.service.id' "$work/body")
status=$(req PUT /categories/music/source "$admin_jar" \
  "$(jq -nc --argjson id "$lidarr_id" '{serviceId: $id}')")
expect 200 "$status" "set the music source"
status=$(req PUT /categories/music/source/settings "$admin_jar" '{}')
expect 200 "$status" "save music source settings"
echo "Lidarr set as the music source"

# MusicBrainz and Deezer as music catalogs: Deezer is a type older releases
# do not know, a second catalog role of music beside the default. Both point
# nowhere: nothing is contacted.
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "musicbrainz", "name": "Rollback MusicBrainz", "baseUrl": "http://127.0.0.1:9"}')
expect 202 "$status" "create MusicBrainz"
mb_id=$(jq -r '.service.id' "$work/body")
status=$(req POST /categories/music/roles "$admin_jar" \
  "$(jq -nc --argjson id "$mb_id" '{kind: "catalog", serviceId: $id}')")
expect 201 "$status" "set MusicBrainz as music catalog"
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "deezer", "name": "Rollback Deezer", "baseUrl": "http://127.0.0.1:9", "termsAccepted": true}')
expect 202 "$status" "create Deezer"
deezer_id=$(jq -r '.service.id' "$work/body")
status=$(req POST /categories/music/roles "$admin_jar" \
  "$(jq -nc --argjson id "$deezer_id" '{kind: "catalog", serviceId: $id}')")
expect 201 "$status" "add Deezer as a second music catalog"
echo "MusicBrainz and Deezer set as music catalogs"

# Navidrome as music's consume service: a login, not an API key, and a type
# older releases do not know. Points nowhere as well.
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "navidrome", "name": "Rollback Navidrome", "baseUrl": "http://127.0.0.1:9", "username": "starr", "password": "rollback-navidrome-pass"}')
expect 202 "$status" "create Navidrome"
navidrome_id=$(jq -r '.service.id' "$work/body")
status=$(req POST /categories/music/roles "$admin_jar" \
  "$(jq -nc --argjson id "$navidrome_id" '{kind: "consume", serviceId: $id}')")
expect 201 "$status" "set Navidrome as music consume service"
echo "Navidrome set as the music consume service"

# The wishlist instead of the Lidarr (which stays a service): a built-in
# source type older releases do not know, stored like a service.
status=$(req PUT "/categories/music/source/wishlist?confirm=true" "$admin_jar" '{}')
expect 200 "$status" "choose the wishlist for music"
wishlist_id=$(jq -r '.source.serviceId' "$work/body")
echo "wishlist chosen as the music source"

# Whisparr as the adult source: a source role in a category older releases
# have no source for. Points nowhere as well; the category stays off.
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "whisparr", "name": "Rollback Whisparr", "baseUrl": "http://127.0.0.1:9", "apiKey": "rollback-whisparr-key-0123456789"}')
expect 202 "$status" "create Whisparr"
whisparr_id=$(jq -r '.service.id' "$work/body")
status=$(req PUT /categories/adult/source "$admin_jar" \
  "$(jq -nc --argjson id "$whisparr_id" '{serviceId: $id}')")
expect 200 "$status" "set the adult source"
status=$(req PUT /categories/adult/source/settings "$admin_jar" '{}')
expect 200 "$status" "save adult source settings"
echo "Whisparr set as the adult source"

# The Apple Podcasts directory as the podcasts catalog, with a country as its
# relevance: a type and a catalog category older releases do not know. Points
# nowhere: nothing is contacted.
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "itunes", "name": "Rollback Podcasts", "baseUrl": "http://127.0.0.1:9"}')
expect 202 "$status" "create the podcast directory"
itunes_id=$(jq -r '.service.id' "$work/body")
status=$(req POST /categories/podcasts/roles "$admin_jar" \
  "$(jq -nc --argjson id "$itunes_id" '{kind: "catalog", serviceId: $id}')")
expect 201 "$status" "set the podcast directory as podcasts catalog"
itunes_role=$(jq -r --argjson id "$itunes_id" \
  '.catalogs[] | select(.serviceId == $id) | .id' "$work/body")
status=$(req PUT "/categories/podcasts/roles/$itunes_role/relevance" "$admin_jar" \
  '{"originalLanguages": [], "providerRegion": null, "providers": [], "releaseRegion": null, "excludedGenres": [], "country": "GB"}')
expect 200 "$status" "set the podcast country"
echo "podcast directory set as the podcasts catalog (country GB)"

# Audiobookshelf as the podcasts source: a source role in a category older
# releases have no source for, of a type they may not know. Points nowhere;
# its library and folder are written into the database below (the settings
# endpoint only takes what the source's lists offer).
status=$(req POST /services "$admin_jar" \
  '{"adapterType": "audiobookshelf", "name": "Rollback Audiobookshelf", "baseUrl": "http://127.0.0.1:9", "apiKey": "rollback-abs-key-0123456789"}')
expect 202 "$status" "create Audiobookshelf"
abs_id=$(jq -r '.service.id' "$work/body")
status=$(req PUT /categories/podcasts/source "$admin_jar" \
  "$(jq -nc --argjson id "$abs_id" '{serviceId: $id}')")
expect 200 "$status" "set the podcasts source"
echo "Audiobookshelf set as the podcasts source"

log "stopping the current build"
kill "$server_pid"
wait "$server_pid" 2>/dev/null || true
server_pid=
ls "$data"

# Adult scene requests as the current build stores them:
# a scene keyed by its StashDB UUID, the member's waiting request and an
# approved one with its acquisition at the Whisparr above. Written directly:
# requesting through the API would need a StashDB, and nothing is contacted.
log "adding adult scene requests, a podcast with its request and the podcast source's library"
python3 - "$data/starr.db" "$member_user" "$whisparr_id" "$abs_id" "$wishlist_id" <<'PY'
import sqlite3, sys

db, member = sys.argv[1], sys.argv[2]
whisparr, abs_id, wishlist = (int(arg) for arg in sys.argv[3:6])
at = "2026-11-01T11:00:00.000Z"
con = sqlite3.connect(db)
cur = con.cursor()
(member_id,) = cur.execute("SELECT id FROM member WHERE username = ?", (member,)).fetchone()
for n, (title, state) in enumerate([("Scene A", "pending_approval"), ("Scene B", "submitted")]):
    cur.execute(
        "INSERT INTO catalog_item (kind, title, poster_path, created_at, updated_at)"
        " VALUES ('scene', ?, ?, ?, ?)",
        (title, f"stashdb:1a6e0000-0000-4000-8000-00000000000{n}", at, at),
    )
    item = cur.lastrowid
    cur.execute(
        "INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (?, 'stashdb_scene', ?)",
        (item, f"5ce0e000-0000-4000-8000-00000000000{n}"),
    )
    cur.execute(
        "INSERT INTO request (member_id, catalog_item_id, category, state, created_at, updated_at)"
        " VALUES (?, ?, 'adult', ?, ?, ?)",
        (member_id, item, state, at, at),
    )
    request = cur.lastrowid
    acquisition = None
    if state == "submitted":
        cur.execute(
            "INSERT INTO acquisition (catalog_item_id, service_instance_id, category, state,"
            " quality_profile_id, root_folder_path, submitted_at, starr_added, starr_monitored,"
            " created_at, updated_at)"
            " VALUES (?, ?, 'adult', 'submitted', 3, '/data/private', ?, 1, 1, ?, ?)",
            (item, whisparr, at, at, at),
        )
        acquisition = cur.lastrowid
    cur.execute(
        "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision,"
        " acquisition_id, decided_at)"
        " VALUES (?, ?, ?, ?, ?, ?)",
        (request, member_id, item, "approved" if acquisition else "pending_approval",
         acquisition, at if acquisition else None),
    )
    cur.execute(
        "INSERT INTO request_event (request_id, at, to_state, trigger, actor)"
        " VALUES (?, ?, ?, 'member', ?)",
        (request, at, state, member),
    )
# Two albums on the wishlist: one waiting for the music server, one an admin
# marked as arrived by hand (releases before 0.17.0 do not know the mark).
cur.execute(
    "INSERT INTO catalog_item (kind, title, created_at, updated_at)"
    " VALUES ('artist', 'Artist W', ?, ?)",
    (at, at),
)
artist = cur.lastrowid
cur.execute(
    "INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (?, 'mb_artist', ?)",
    (artist, "a27e0000-0000-4000-8000-000000000001"),
)
for n, (title, state) in enumerate([("Album W", "submitted"), ("Album H", "available")], 1):
    cur.execute(
        "INSERT INTO catalog_item (kind, parent_id, title, created_at, updated_at)"
        " VALUES ('album', ?, ?, ?, ?)",
        (artist, title, at, at),
    )
    album = cur.lastrowid
    cur.execute(
        "INSERT INTO catalog_key (catalog_item_id, scheme, value)"
        " VALUES (?, 'mb_release_group', ?)",
        (album, f"a1b00000-0000-4000-8000-00000000000{n}"),
    )
    cur.execute(
        "INSERT INTO request (member_id, catalog_item_id, category, state, created_at, updated_at)"
        " VALUES (?, ?, 'music', ?, ?, ?)",
        (member_id, artist, state, at, at),
    )
    request = cur.lastrowid
    cur.execute(
        "INSERT INTO acquisition (catalog_item_id, service_instance_id, category, state,"
        " quality_profile_id, root_folder_path, submitted_at, available_at, starr_added,"
        " starr_monitored, created_at, updated_at)"
        " VALUES (?, ?, 'music', ?, 0, 'wishlist', ?, ?, 0, 0, ?, ?)",
        (album, wishlist, state, at, at if state == "available" else None, at, at),
    )
    cur.execute(
        "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision,"
        " acquisition_id, decided_at) VALUES (?, ?, ?, 'approved', ?, ?)",
        (request, member_id, album, cur.lastrowid, at),
    )
cur.execute(
    "INSERT INTO album_match (catalog_item_id, marked_at, marked_by) VALUES (?, ?, 'admin')",
    (album, at),
)
# ... because of an album on a music server without a MusicBrainz ID.
cur.execute(
    "INSERT INTO server_album_match (catalog_item_id, service_instance_id, remote_id, state,"
    " title, found_at, last_seen, decided_at) VALUES (?, ?, 'al-1', 'confirmed', 'Album H',"
    " ?, ?, ?)",
    (album, wishlist, at, at, at),
)
cur.execute(
    "INSERT INTO server_album_match (catalog_item_id, service_instance_id, remote_id, state,"
    " title, found_at, last_seen) SELECT id, ?, 'al-2', 'suggested', title, ?, ?"
    " FROM catalog_item WHERE title = 'Album W'",
    (wishlist, at, at),
)
# Services the admin runs, one of which has the waiting album and another
# passed it on (releases before 0.17.0 know none of it).
for position, (name, role) in enumerate(
    [("First", "adapter"), ("Second", "adapter"), ("Sorter", "sorter")], 1
):
    cur.execute(
        "INSERT INTO acquisition_service (name, role, position, key_hash, created_at,"
        " key_created_at, last_used_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        (name, role, position, bytes([position]) * 32, at, at, at),
    )
cur.execute(
    "INSERT INTO acquisition_offer (acquisition_id, service_id, offered_at, status, progress,"
    " message, reported_at) SELECT id, 2, ?1, 'downloading', 0.6, 'text', ?1 FROM acquisition"
    " WHERE root_folder_path = 'wishlist' AND state = 'submitted'",
    (at,),
)
assert cur.rowcount == 1, "no album to report on"
for table, column in [("acquisition_pass", "how"), ("acquisition_again", "reason")]:
    cur.execute(
        f"INSERT INTO {table} (acquisition_id, service_id, {column}, at)"
        " SELECT acquisition_id, 1, 'x', ? FROM acquisition_offer",
        (at,),
    )
cur.execute(
    "INSERT INTO acquisition_had (acquisition_id, service_id)"
    " SELECT acquisition_id, service_id FROM acquisition_offer"
)
cur.execute(
    "INSERT INTO acquisition_sorting (acquisition_id, delivery, question, findings)"
    " SELECT acquisition_id, 1, 'x', '{}' FROM acquisition_offer"
)
# An album on its way to the wishlist when the release was rolled back.
cur.execute(
    "INSERT INTO acquisition_move (acquisition_id, requested_at, requested_by)"
    " SELECT id, ?, 'admin' FROM acquisition WHERE root_folder_path = 'wishlist'"
    " AND state = 'submitted'",
    (at,),
)
assert cur.rowcount == 1, "no album to move"
# Its source has all of it (a column releases before 0.17.0 do not know).
cur.execute(
    "UPDATE acquisition SET source_tracks = 12 WHERE root_folder_path = 'wishlist'"
    " AND state = 'submitted'"
)
# A podcast as the current build records it from the directory: kind
# `podcast`, keyed by its iTunes id and its feed hash (placeholders).
cur.execute(
    "INSERT INTO catalog_item (kind, title, poster_path, metadata, metadata_source,"
    " metadata_fetched_at, metadata_expires_at, created_at, updated_at)"
    " VALUES ('podcast', 'Podcast A', 'itunes:is1-ssl~Podcasts~a.jpg',"
    " '{\"author\":\"Publisher A\",\"episodeCount\":12}', 'itunes', ?, ?, ?, ?)",
    (at, "2026-11-02T11:00:00.000Z", at, at),
)
item = cur.lastrowid
cur.executemany(
    "INSERT INTO catalog_key (catalog_item_id, scheme, value) VALUES (?, ?, ?)",
    [(item, "itunes_podcast", "1000000001"), (item, "podcast_feed", "ab" * 32)],
)
# The member's podcast request, available, with its acquisition at the
# Audiobookshelf source (no quality profile, `<library>/<folder>` as root
# folder).
cur.execute(
    "INSERT INTO acquisition (catalog_item_id, service_instance_id, category, state,"
    " quality_profile_id, root_folder_path, submitted_at, starr_added, starr_monitored,"
    " created_at, updated_at)"
    " VALUES (?, ?, 'podcasts', 'available', 0, ?, ?, 1, 1, ?, ?)",
    (item, abs_id,
     "00000000-0000-4000-8000-0000000000a1/00000000-0000-4000-8000-0000000000f1", at, at, at),
)
acquisition = cur.lastrowid
cur.execute(
    "INSERT INTO request (member_id, catalog_item_id, category, state, created_at, updated_at)"
    " VALUES (?, ?, 'podcasts', 'available', ?, ?)",
    (member_id, item, at, at),
)
request = cur.lastrowid
cur.execute(
    "INSERT INTO request_item (request_id, member_id, catalog_item_id, decision,"
    " acquisition_id, decided_at) VALUES (?, ?, ?, 'approved', ?, ?)",
    (request, member_id, item, acquisition, at),
)
cur.execute(
    "INSERT INTO request_event (request_id, at, to_state, trigger, actor)"
    " VALUES (?, ?, 'available', 'member', ?)",
    (request, at, member),
)
# The podcast source's library and folder (placeholder ids).
cur.execute(
    "UPDATE service_role SET source_library_id = ?, source_folder_id = ?"
    " WHERE service_instance_id = ? AND kind = 'source' AND category = 'podcasts'",
    ("00000000-0000-4000-8000-0000000000a1", "00000000-0000-4000-8000-0000000000f1", abs_id),
)
assert cur.rowcount == 1, "no podcasts source role"
# Deezer mappings as the current build stores them (placeholder ids): an
# album mapped to a release group, an artist not found yet.
cur.executemany(
    "INSERT INTO deezer_mapping (kind, deezer_id, mbid, method, checked_at, retry_after)"
    " VALUES (?, ?, ?, ?, ?, ?)",
    [("album", 1000001, "00000000-0000-4000-8000-0000000000d1", "url", at, None),
     ("artist", 1000002, None, "credit", at, "2026-11-15T11:00:00.000Z")],
)
# A waiting import of the member's past plays from the Navidrome, with its
# login (no real one, it opens with no key).
cur.execute(
    "INSERT INTO play_import (member_id, source, service_instance_id, state, created_at, plays,"
    " short_plays, private_session, not_music, incomplete, not_heard)"
    " SELECT ?, 3, id, 'waiting', ?, 0, 0, 0, 0, 0, 0 FROM service_instance"
    " WHERE adapter_type = 'navidrome'",
    (member_id, at),
)
assert cur.rowcount == 1, "no Navidrome"
cur.execute(
    "INSERT INTO play_import_login (import_id, recipient, sealed, expires_at)"
    " VALUES (?, 'placeholder', x'00', '2026-11-02T11:00:00.000Z')",
    (cur.lastrowid,),
)
# The Navidrome's tracks as the current build stores them, one of them what
# the member heard, the other gone (placeholders).
cur.executemany(
    "INSERT INTO track (service_instance_id, remote_id, library_id, path, artist, title,"
    " compilation, missing_runs, missing_since, gone_since)"
    " SELECT id, ?, '1', ?, 'Placeholder Artist', 'Placeholder Track', 0, ?, ?, ?"
    " FROM service_instance WHERE adapter_type = 'navidrome'",
    [("placeholder-1", "placeholder/1.flac", 0, None, None),
     ("placeholder-2", "placeholder/2.flac", 2, at, at)],
)
cur.execute(
    "INSERT INTO track_listing (service_instance_id, listed_at, matched_rules)"
    " SELECT id, ?, 1 FROM service_instance WHERE adapter_type = 'navidrome'",
    (at,),
)
cur.execute(
    "INSERT INTO song_track (service_instance_id, song_id, track_id, method)"
    " SELECT t.service_instance_id, s.id, t.id, 4 FROM track t, song s"
    " WHERE t.remote_id = 'placeholder-1'",
)
assert cur.rowcount >= 1, "no song was matched"
# The sound analysis: on, one track measured, a run done and the next queued.
cur.execute(
    "INSERT INTO app_meta (key, value) VALUES ('audio_analysis',"
    " '{\"on\":true,\"start\":60,\"end\":360,\"time_zone\":\"Europe/Vienna\"}')"
)
cur.execute(
    "INSERT INTO track_sound (track_id, analysis, analysis_version, version, state, failures,"
    " tried_at, model, model_version) SELECT id, '{}', 1, 1, 'measured', 0, ?, 'MSD_musicnn', 1"
    " FROM track WHERE remote_id = 'placeholder-1'",
    (at,),
)
cur.execute(
    "INSERT INTO track_vector (track_id, model, model_version, vector, tag_logits,"
    " tag_probabilities, pooled) SELECT id, 'MSD_musicnn', 1, zeroblob(400), zeroblob(100),"
    " zeroblob(100), zeroblob(3012) FROM track WHERE remote_id = 'placeholder-1'"
)
cur.execute(
    "INSERT INTO job (kind, unique_key, trigger, run_after, max_attempts, created_at)"
    " VALUES ('audio.analyse', 'kind:audio.analyse', 'schedule', ?, 2, ?)",
    (at, at),
)
cur.execute(
    "INSERT INTO run (job_id, kind, trigger, attempt, state, report, expectation, started_at,"
    " finished_at) VALUES (0, 'audio.analyse', 'schedule', 1, 'succeeded',"
    " '{\"total\":1,\"succeeded\":1,\"failed\":0,\"skipped\":0,\"counters\":{},"
    "\"expectation\":{\"status\":\"met\"},\"items\":[]}', 'met', ?, ?)",
    (at, at),
)
# The member's mixes: turned on, one built and kept as a playlist.
(navidrome,) = cur.execute(
    "SELECT id FROM service_instance WHERE adapter_type = 'navidrome'"
).fetchone()
cur.execute(
    "INSERT INTO mix_setting (member_id, time_zone, since, build_after)"
    " VALUES (?, 'Europe/Vienna', ?, ?)",
    (member_id, at, at),
)
cur.execute("INSERT INTO mix (member_id, family, enabled) VALUES (?, 'on_repeat', 1)", (member_id,))
cur.execute(
    "INSERT INTO mix_edition (mix_id, service_instance_id, built_at, seed, engine_version,"
    " about, tracks) VALUES (?, ?, ?, 1, 1, '{\"on_repeat\":{\"since\":0,\"plays\":9}}', '[]')",
    (cur.lastrowid, navidrome, at),
)
whole = cur.lastrowid
# An artist they want in no mix took a track from it; not written yet.
cur.execute(
    "INSERT INTO mix_statement (member_id, kind, artist, artist_name, stated_at)"
    " VALUES (?, 'not_artist', '[\"artist a\"]', 'Artist A', ?)",
    (member_id, at),
)
cur.execute(
    "INSERT INTO mix_edition (mix_id, service_instance_id, built_at, seed, engine_version,"
    " about, tracks, replaces, shortened) SELECT mix_id, service_instance_id, built_at, seed,"
    " engine_version, about, tracks, id, 1 FROM mix_edition WHERE id = ?",
    (whole,),
)
cur.execute(
    "INSERT INTO mix_target (member_id, family, service_instance_id, owner_id, edition_id,"
    " playlist_id, written_edition_id, written_name, written, check_after)"
    " VALUES (?, 'on_repeat', ?, 'account-a', ?, 'playlist-a', ?, 'On repeat', '[1]', ?)",
    (member_id, navidrome, cur.lastrowid, whole, at),
)
# A kind of mix releases before 0.17.0 do not know, in their account too.
cur.execute("INSERT INTO mix (member_id, family, enabled) VALUES (?, 'party', 1)", (member_id,))
cur.execute(
    "INSERT INTO mix_edition (mix_id, service_instance_id, built_at, seed, engine_version,"
    " about, tracks) VALUES (?, ?, ?, 1, 3, '{\"occasion\":{\"occasion\":\"party\",\"songs\":9}}',"
    " '[]')",
    (cur.lastrowid, navidrome, at),
)
cur.execute(
    "INSERT INTO mix_target (member_id, family, service_instance_id, owner_id, edition_id,"
    " playlist_id, written_edition_id, written_name, written, check_after)"
    " VALUES (?, 'party', ?, 'account-a', ?, 'playlist-b', ?, 'Party', '[1]', ?)",
    (member_id, navidrome, cur.lastrowid, cur.lastrowid, at),
)
# Which artist a name in their plays stands for, and that they wait for more.
cur.execute(
    "INSERT INTO artist_match (member_id, artist, mbid, by_member, searched_at)"
    " VALUES (?, 'artist a', '00000000-0000-4000-8000-0000000000a1', 0, ?)",
    (member_id, at),
)
cur.execute(
    "INSERT INTO artist_match_request (member_id, requested_at, run_after) VALUES (?, ?, ?)",
    (member_id, at, at),
)
# An edition they keep, still to be written.
cur.execute(
    "INSERT INTO kept_mix (member_id, family, service_instance_id, owner_id, built_at, name,"
    " language, seed, about, tracks, check_after)"
    " VALUES (?, 'on_repeat', ?, 'account-a', ?, 'On repeat (January 1, 2026)', 'en', 1, '{}',"
    " '[1]', ?)",
    (member_id, navidrome, at, at),
)
# The member waits for Spotify and was reminded: a notification kind and an
# email choice releases before 0.13.0 do not know, beside ones every release
# knows. The reminder's email is still to be sent.
cur.execute(
    "INSERT INTO spotify_request (member_id, requested_at, reminded_for) VALUES (?, ?, ?)",
    (member_id, at, at),
)
cur.execute(
    "INSERT INTO notification_channel (kind, name, settings, admin_events, created_at, updated_at)"
    " VALUES ('email', 'Rollback mail', ?, ?, ?, ?)",
    ('{"host": "127.0.0.1", "port": 9, "security": "none", "fromAddress": "starr@example.com"}',
     '["acquisition_failed", "service_failing", "service_recovered"]', at, at),
)
channel = cur.lastrowid
for kind, title in [("request_available", "Podcast A"), ("spotify_reminder", "Spotify")]:
    cur.execute(
        "INSERT INTO member_notification_pref (member_id, kind, email) VALUES (?, ?, 1)",
        (member_id, kind),
    )
    cur.execute(
        "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)"
        " VALUES (?, ?, json_object('title', ?, 'category', 'music'), ?, ?)",
        (member_id, kind, title, f"rollback:{kind}", at),
    )
cur.execute(
    "INSERT INTO notification_delivery (notification_id, channel_id, state, next_attempt_at,"
    " created_at, updated_at) VALUES (?, ?, 'pending', ?, ?, ?)",
    (cur.lastrowid, channel, at, at, at),
)
# The admins were told about an outage that is not over (kinds releases before
# 0.17.0 do not know), beside a kind every release knows; still to be sent.
for kind, payload in [
    ("acquisition_failed", '{"title": "Podcast A", "category": "podcasts"}'),
    ("service_failing", '{"title": "Service A", "category": "service", "services":'
     ' [{"name": "Service A", "error": "transient", "since": "2026-01-01T00:00:00.000Z"}]}'),
]:
    cur.execute(
        "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)"
        " VALUES (NULL, ?, ?, ?, ?)",
        (kind, payload, f"rollback:{kind}", at),
    )
cur.execute(
    "INSERT INTO notification_delivery (notification_id, channel_id, state, next_attempt_at,"
    " created_at, updated_at) VALUES (?, ?, 'pending', ?, ?, ?)",
    (cur.lastrowid, channel, at, at, at),
)
# An announcement to the member, its email still to be sent, and a member who
# switched such emails off.
cur.execute(
    "INSERT INTO announcement (send_key, title, text, audience, by_email, recipients, emails,"
    " sent_by, sent_at)"
    " VALUES ('rollback', 'Down on Sunday', 'From 10 to 12.', '{\"kind\":\"everybody\"}', 1, 1, 1,"
    " 'admin', ?)",
    (at,),
)
announcement = cur.lastrowid
cur.execute(
    "INSERT INTO notification (member_id, kind, payload, dedup_key, created_at)"
    " VALUES (?, 'announcement', json_object('title', '', 'category', 'announcement',"
    " 'announcement_id', ?), ?, ?)",
    (member_id, announcement, f"announcement:{announcement}", at),
)
cur.execute(
    "INSERT INTO notification_delivery (notification_id, channel_id, state, next_attempt_at,"
    " created_at, updated_at) VALUES (?, ?, 'pending', ?, ?, ?)",
    (cur.lastrowid, channel, at, at, at),
)
cur.execute("INSERT INTO announcement_email_off (member_id) VALUES (?)", (member_id,))
cur.execute("UPDATE service_instance SET outage_notice = 'sent' WHERE id = ?", (navidrome,))
# Albums the member noted as missing (placeholders): typed and with a
# suggestion, by its Deezer ID alone, and one that became their request.
for title, deezer_id, state, group in [
    ("Placeholder Harbour", None, "open", None),
    (None, 1003, "open", None),
    ("Placeholder Tide", None, "found", "00000000-0000-4000-8000-0000000000b2"),
]:
    cur.execute(
        "INSERT INTO album_entry (mb_artist, artist_name, title, deezer_id, state,"
        " release_group, found_by, found_at, next_check_at, created_at, updated_at)"
        " VALUES ('00000000-0000-4000-8000-0000000000a1', 'Artist A', ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (title, deezer_id, state, group, group and "admin", group and at, at, at, at),
    )
    note = cur.lastrowid
    cur.execute(
        "INSERT INTO album_entry_member (entry_id, member_id, state, request_id, created_at)"
        " SELECT ?, ?, ?, CASE WHEN ? = 'found' THEN (SELECT max(id) FROM request"
        " WHERE member_id = ?) END, ?",
        (note, member_id, "requested" if group else "waiting", state, member_id, at),
    )
    cur.execute(
        "INSERT INTO album_entry_candidate (entry_id, release_group, found_by, title,"
        " artist_name, created_at) VALUES (?, ?, 'title', 'Placeholder Harbor', 'Artist A', ?)",
        (note, group or "00000000-0000-4000-8000-0000000000b1", at),
    )
cur.execute(
    "INSERT INTO job (kind, unique_key, trigger, run_after, max_attempts, created_at)"
    " VALUES ('album-notes.check', 'kind:album-notes.check', 'schedule', ?, 2, ?)",
    (at, at),
)
con.commit()
con.close()
print("two adult scene requests, an album on the wishlist and one marked by hand, a podcast with its request, the podcast source's library, two Deezer mappings, a waiting import of past plays, a reminder about Spotify, an outage, an announcement and three missing albums added")
PY

# --- 2. previous release on the migrated database --------------------------

log "starting $image on the migrated data dir"
# Run as the invoking user so the data dir written by the current build stays
# readable and writable (the image defaults to uid 1000).
docker run -d --name "$container" \
  --user "$(id -u):$(id -g)" \
  -v "$data:/config" \
  -p "127.0.0.1:$port:7979" \
  -e STARR_PUBLIC_URL="$origin" \
  --health-interval=2s --health-start-period=10s --health-retries=3 \
  "$image" >/dev/null

health=
for _ in $(seq 1 60); do
  health=$(docker inspect -f '{{.State.Status}}/{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$container")
  case "$health" in
  running/healthy) break ;;
  running/*) sleep 1 ;;
  *) fail "previous release stopped: $health" ;;
  esac
done
[ "$health" = running/healthy ] || fail "previous release not healthy: $health"
echo "container healthy"

# --- 3. fatal checks --------------------------------------------------------

log "fatal checks"
status=$(req GET /health "$work/anon.jar")
expect 200 "$status" "GET /health"
echo "ok   GET /health"

for who in admin member; do
  user_var="${who}_user" pass_var="${who}_pass"
  jar="$work/$who-old.jar"
  status=$(req POST /auth/login "$jar" \
    "$(jq -nc --arg u "${!user_var}" --arg p "${!pass_var}" '{username: $u, password: $p}')")
  expect 200 "$status" "$who login"
  echo "ok   POST /auth/login ($who)"
  status=$(req GET /auth/me "$jar")
  expect 200 "$status" "$who GET /auth/me"
  me=$(jq -r '.username' "$work/body")
  [ "$me" = "${!user_var}" ] || fail "$who GET /auth/me: unexpected body $(head -c 500 "$work/body")"
  echo "ok   GET /auth/me ($who)"
done

status=$(req GET /categories "$work/admin-old.jar")
expect 200 "$status" "admin GET /categories"
music_source=$(jq -r '.[] | select(.category == "music") | .source.adapterType' "$work/body")
[ "$music_source" = wishlist ] || fail "GET /categories: music source missing: $(head -c 500 "$work/body")"
echo "ok   GET /categories (music source wishlist)"
music_catalogs=$(jq -r '.[] | select(.category == "music") | .catalogs | length' "$work/body")
[ "$music_catalogs" = 2 ] || fail "GET /categories: music catalogs missing: $(head -c 500 "$work/body")"
adult_source=$(jq -r '.[] | select(.category == "adult") | .source.adapterType' "$work/body")
[ "$adult_source" = whisparr ] || fail "GET /categories: adult source missing: $(head -c 500 "$work/body")"
echo "ok   GET /categories (adult source whisparr)"

# The wishlist is a service row of a type the older release does not know:
# the list keeps it and every service beside it.
status=$(req GET /services "$work/admin-old.jar")
expect 200 "$status" "admin GET /services with a wishlist"
for type in lidarr navidrome wishlist; do
  jq -e --arg t "$type" 'any(.[]; .adapterType == $t)' "$work/body" >/dev/null 2>&1 ||
    fail "GET /services: $type missing: $(head -c 500 "$work/body")"
done
echo "ok   GET /services (lidarr, navidrome and the wishlist)"

# Lists with categories an older release may not know (podcasts on and
# granted to the member, audiobooks preset in the invitation): the previous
# release must keep everything it knows, whatever it does with the others.
status=$(req GET /members "$work/admin-old.jar")
expect 200 "$status" "admin GET /members with podcast entitlements"
movies=$(jq -r --arg u "$member_user" \
  '.[] | select(.username == $u) | .entitlements[] | select(.category == "movies") | .enabled' \
  "$work/body")
[ "$movies" = true ] || fail "GET /members: member or movies entitlement missing: $(head -c 500 "$work/body")"
echo "ok   GET /members (member with movies, podcasts granted)"
status=$(req GET /invitations "$work/admin-old.jar")
expect 200 "$status" "admin GET /invitations with an audiobooks preset"
music=$(jq -r '.[0].presetEntitlements[] | select(.category == "music") | .enabled' "$work/body")
[ "$music" = true ] || fail "GET /invitations: music preset missing: $(head -c 500 "$work/body")"
echo "ok   GET /invitations (music preset, audiobooks preset)"
status=$(req GET /me "$work/member-old.jar")
expect 200 "$status" "member GET /me with podcast entitlements"
mode=$(jq -r '.entitlements[] | select(.category == "movies") | .requestMode' "$work/body")
[ "$mode" = auto ] || fail "GET /me: movies entitlement missing: $(head -c 500 "$work/body")"
echo "ok   GET /me (movies auto, podcasts granted)"

# The request lists with adult scene requests and a podcast request present:
# an older release without a media kind for scenes or podcasts leaves them
# out; either way the whole list must not fail.
for who_path in admin:/admin/requests admin:/admin/approvals admin:/admin/acquisitions \
  member:/requests; do
  who=${who_path%%:*} path=${who_path#*:}
  status=$(req GET "$path" "$work/$who-old.jar")
  expect 200 "$status" "$who GET $path with adult scene and podcast requests"
  echo "ok   GET $path ($who, adult scene and podcast requests present)"
  case $path in
  /admin/requests | /admin/acquisitions | /requests)
    grep -q 'Album W' "$work/body" || fail "$who GET $path: the album on the wishlist is missing"
    ;;
  esac
done

# The album marked by hand is still there after the older release synced, and
# nobody is told a second time.
status=$(req POST /jobs/acquisitions.sync/trigger "$work/admin-old.jar" '{}')
expect 202 "$status" "trigger acquisitions.sync"
sleep 5
status=$(req GET /requests "$work/member-old.jar")
expect 200 "$status" "member GET /requests after a sync"
jq -e 'any(.[]; .state == "available" and any(.items[]; .album.title == "Album H"))' \
  "$work/body" >/dev/null 2>&1 ||
  fail "GET /requests: the album marked by hand is not available: $(head -c 800 "$work/body")"
status=$(req GET /notifications "$work/member-old.jar")
expect 200 "$status" "member GET /notifications after a sync"
jq -e 'all(.items[]; .title != "Artist W")' "$work/body" >/dev/null 2>&1 ||
  fail "GET /notifications: told about the album marked by hand: $(head -c 800 "$work/body")"
echo "ok   the album marked by hand stays available, without a notification"

# Notifications and email choices with a kind beside `request_available`: the
# previous release must answer and keep the kind it knows, whether or not it
# knows the other one. These checks compare against the previous release:
# revisit them at each release, and assert only what every release since the
# seeded data was introduced keeps, never the absence of something newer. A
# new notification kind belongs in the seed above, so the release after it is
# checked against a previous release that does not know it.
status=$(req GET /notifications "$work/member-old.jar")
expect 200 "$status" "member GET /notifications with a reminder about Spotify and an announcement"
kinds=$(jq -c '[.items[]?.kind]' "$work/body" 2>/dev/null || echo '?')
jq -e 'any(.items[]?; .kind == "request_available")' "$work/body" >/dev/null 2>&1 ||
  fail "GET /notifications: request_available missing from kinds $kinds"
status=$(req GET /me/notification-preferences "$work/member-old.jar")
expect 200 "$status" "member GET /me/notification-preferences with a reminder about Spotify"
email=$(jq -c '.email' "$work/body" 2>/dev/null || echo '?')
jq -e 'any(.email[]?; . == "request_available")' "$work/body" >/dev/null 2>&1 ||
  fail "GET /me/notification-preferences: request_available missing from email $email"
echo "ok   GET /notifications and /me/notification-preferences (kinds $kinds, email $email)"
status=$(req GET /me/mixes "$work/member-old.jar")
expect 200 "$status" "member GET /me/mixes with a mix for a party"
mixes=$(jq -c '[.mixes[]?.family] | unique' "$work/body" 2>/dev/null || echo '?')
jq -e 'any(.mixes[]?; .family == "onRepeat" and .enabled)' "$work/body" >/dev/null 2>&1 ||
  fail "GET /me/mixes: onRepeat missing from $mixes"
echo "ok   GET /me/mixes ($mixes)"
status=$(req GET /admin/notifications "$work/admin-old.jar")
expect 200 "$status" "admin GET /admin/notifications with an outage"
kinds=$(jq -c '[.items[]?.kind]' "$work/body" 2>/dev/null || echo '?')
jq -e 'any(.items[]?; .kind == "acquisition_failed")' "$work/body" >/dev/null 2>&1 ||
  fail "GET /admin/notifications: acquisition_failed missing from kinds $kinds"
status=$(req GET /admin/notification-channels "$work/admin-old.jar")
expect 200 "$status" "admin GET /admin/notification-channels with the outage kinds chosen"
events=$(jq -c '.[0].adminEvents' "$work/body" 2>/dev/null || echo '?')
jq -e 'any(.[]; any(.adminEvents[]?; . == "acquisition_failed"))' "$work/body" >/dev/null 2>&1 ||
  fail "GET /admin/notification-channels: acquisition_failed missing from $events"
echo "ok   GET /admin/notifications and /admin/notification-channels (kinds $kinds, events $events)"

# --- 4. non-fatal checks ----------------------------------------------------

log "non-fatal checks (known gap: older releases may not parse newer enum values)"
broken=0
check() {
  local who=$1 path=$2 status
  status=$(req GET "$path" "$work/$who-old.jar")
  if [ "$status" = 200 ]; then
    printf 'ok   %-28s (%s)\n' "GET $path" "$who"
  else
    broken=$((broken + 1))
    printf 'FAIL %-28s (%s) HTTP %s: %s\n' "GET $path" "$who" "$status" "$(head -c 200 "$work/body")"
  fi
}
for path in /members /invitations /admins /services /categories /admin/requests \
  /admin/approvals /admin/acquisitions /admin/notifications /runs /system/status; do
  check admin "$path"
done
for path in /me /me/sessions /requests /follows /notifications; do
  check member "$path"
done

log "result"
echo "fatal checks passed: the previous release serves login on the new schema"
if [ "$broken" -gt 0 ]; then
  echo "non-fatal: $broken endpoint(s) failed on the previous release (see above)"
else
  echo "non-fatal: all checked endpoints work on the previous release"
fi
