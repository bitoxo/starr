# German glossary

Terms the German UI uses, so every translated string says the same thing the same way. When you
add or change German strings, use these words; if a term is missing or feels wrong, propose a
change to this table in the same pull request.

## Style

- Address the reader informally with **du**, lower-case (du, dich, dein). Never "Sie".
- Keep it short and friendly like the English. No "Bitte" in front of every instruction.
- Buttons and menu entries are imperatives or short infinitives: „Anmelden“, „Speichern“,
  „Anfragen“, „Zur Anmeldung“.
- Product and service names stay as they are: Starr, Radarr, Sonarr, Lidarr, Whisparr, Jellyfin,
  Emby, Navidrome, Audiobookshelf, TMDB, MusicBrainz, ListenBrainz, StashDB, Apple Podcasts,
  Discord, JustWatch, TOTP.
- Members read no service names and no „Katalog“: their texts say what they can do, not which
  service does it („Das lässt sich gerade nicht laden. Versuch es gleich noch einmal.“). Exceptions:
  Spotify and ListenBrainz on the listening page, where members act in those services themselves; a
  connected server appears there under the name the admin gave it. Names,
  causes and fixes belong in admin texts. A test guards `member.json` and the member-facing parts of
  `common.json` and `auth.json`.
- One word per thing, also across screens: an album is „Album“, never „Platte“.
- Typography: German quotes „…“, an en dash with spaces ( – ), the ellipsis character … (after a
  non-breaking space when it follows a whole word: „Lädt …“), a non-breaking space between a number
  and its unit („5 min“, „62 %“).
- Dates, times and numbers are formatted by the app, never written into a string.
- Keep every `{{variable}}` and every markup tag exactly as in English. German needs the plural
  forms `_one` and `_other`.
- German runs about a third longer than English. Prefer short words for buttons, tabs and chips.
- A `{{source}}` or `{{library}}` variable is usually a service name („Radarr“, „Jellyfin“), but
  can fall back to „der Quelle“ / „dem Medienserver“. Build those sentences so the variable stands
  in the dative, mostly after „in“ or „bei“: „Download läuft in {{source}}“, „Bei {{source}}
  eingereicht“. Avoid the nominative („{{source}} sucht …“).

## Terms

| English                                 | Deutsch                                    | Note                                                                                                          |
| --------------------------------------- | ------------------------------------------ | ------------------------------------------------------------------------------------------------------------- |
| request (noun / verb)                   | Anfrage / anfragen                         | „Angefragt“, „wieder anfragbar“                                                                               |
| member                                  | Mitglied                                   | member view: Mitgliederansicht                                                                                |
| admin                                   | Admin                                      | der Admin, die Admins; „Administratorkonto“ only for an admin account on another server                       |
| announcement                            | Mitteilung                                 | what admins tell members; „Benachrichtigung“ is any entry of the bell                                         |
| category                                | Kategorie                                  |                                                                                                               |
| private category                        | private Kategorie                          | the area: der private Bereich; its name for members and admins: Privat                                        |
| movies / series / music                 | Filme / Serien / Musik                     |                                                                                                               |
| podcasts / audiobooks                   | Podcasts / Hörbücher                       |                                                                                                               |
| season / episode                        | Staffel / Folge                            |                                                                                                               |
| artist / album / track                  | Künstler / Album / Track                   | „Track“, not „Titel“: „Titel“ already means a movie, series or album title; „Trackliste“                      |
| song                                    | Song                                       | a search hit that opens its album; on an album it is a „Track“                                                |
| scene                                   | Szene                                      |                                                                                                               |
| performer                               | Darsteller                                 | StashDB performers in the private category; „Darsteller“ also in the plural                                   |
| title (a catalog item)                  | Titel                                      |                                                                                                               |
| follow / following                      | folgen / Gefolgt                           | „Du folgst dieser Serie“; the artist button: „Folgen“ / „Folge ich“                                           |
| approve / approval                      | freigeben / Freigabe                       | „Wartet auf Freigabe“, „Automatisch freigegeben“                                                              |
| decline, reject                         | ablehnen                                   |                                                                                                               |
| withdraw (by the member)                | zurückziehen                               | also for revoking an invitation                                                                               |
| revoke (a request, by an admin)         | widerrufen                                 |                                                                                                               |
| cancel                                  | abbrechen                                  |                                                                                                               |
| available / partly available            | verfügbar / teilweise verfügbar            | „Bereit zum Anschauen / Anhören“ for “ready to watch / listen to”                                             |
| held                                    | angehalten                                 | a request that waits because writes are paused                                                                |
| Discover                                | Entdecken                                  |                                                                                                               |
| browse                                  | stöbern                                    |                                                                                                               |
| lane (a row of titles on Discover)      | Liste                                      | „Musik-Genre-Listen“; not „Reihe“                                                                             |
| library                                 | Bibliothek                                 |                                                                                                               |
| service                                 | Dienst                                     | a connected app like Radarr or Jellyfin                                                                       |
| media server                            | Medienserver                               | Jellyfin, Emby, Navidrome, Audiobookshelf                                                                     |
| catalog                                 | Katalog                                    | where titles are found (TMDB, MusicBrainz, StashDB); admin texts only                                         |
| source                                  | Quelle                                     | where requests are sent (Radarr, Sonarr, Lidarr, Whisparr)                                                    |
| Starr (a source of music)               | Starr                                      | music without Lidarr; albums are „von Starr übernommen“                                                       |
| waiting for files (a state)             | Wartet auf Dateien                         | no service of the admin’s brings albums; otherwise „Wird gesucht“                                             |
| acquisition                             | Beschaffung                                | one request's way through a source; a failed one reads „Download fehlgeschlagen“, as in the bell              |
| release (a downloadable file set)       | Release                                    | das Release                                                                                                   |
| release (a record, an edition)          | Veröffentlichung                           | albums, EPs and singles together (a discography count, a label's list) or one edition; not „Release“          |
| disambiguation                          | Zusatz                                     | the short words that tell two artists or albums of the same name apart; not „Hinweis“                         |
| air date / release date                 | Sendetermin / Erscheinungsdatum            | „sobald sie einen Sendetermin hat“                                                                            |
| download / import                       | Download / Import                          | „Download läuft“, „Import läuft“, „Hängt beim Import“                                                         |
| writes (to a service)                   | Schreibzugriffe                            | Starr changing something in another service (adding a movie, creating an account); „Schreibzugriffe pausiert“ |
| live (account writes)                   | live                                       | „Schreibzugriffe auf Konten sind live“, „live gehen“                                                          |
| account                                 | Konto                                      | admin account: Admin-Konto                                                                                    |
| invitation                              | Einladung                                  |                                                                                                               |
| session                                 | Sitzung                                    |                                                                                                               |
| sign in / sign out                      | anmelden / abmelden                        | the sign-in: die Anmeldung                                                                                    |
| password                                | Passwort                                   |                                                                                                               |
| username / display name                 | Benutzername / Anzeigename                 |                                                                                                               |
| two-step verification, two-factor auth. | Zwei-Faktor-Authentifizierung              | one German term for both English wordings                                                                     |
| authenticator app / recovery code       | Authenticator-App / Wiederherstellungscode |                                                                                                               |
| confirm it's you (elevation)            | Bestätige, dass du es bist                 |                                                                                                               |
| suspend / reactivate                    | sperren / wieder aktivieren                | status: Gesperrt                                                                                              |
| notification / inbox                    | Benachrichtigung / Eingang                 | “needs you”: „wartet auf dich“, also for counts („3 Sachen warten auf dich“)                                  |
| the bell (notification menu)            | die Glocke                                 | „In der Glocke“                                                                                               |
| scan (a server’s accounts or libraries) | neu einlesen                               | „Lies neu ein“                                                                                                |
| streaming service (Netflix & co.)       | Streaming-Dienst                           | not a connected Starr service                                                                                 |
| runs (job runs)                         | Läufe                                      |                                                                                                               |
| setup token                             | Setup-Token                                | der Token                                                                                                     |
| entitlements                            | Berechtigungen                             | what a member may request per category                                                                        |
| request quota                           | Anfragekontingent, Kontingent              | „5 Anfragen in 7 Tagen“; unlimited: „unbegrenzt“                                                              |
| grace period                            | Schonfrist                                 | before a deleted member is gone for good                                                                      |
| operator statement                      | Betreibererklärung                         | the opt-in to Privat                                                                                          |
| root folder                             | Stammordner                                |                                                                                                               |
| quality profile / metadata profile      | Qualitätsprofil / Metadatenprofil          |                                                                                                               |
| monitoring (in a source)                | Überwachung                                | „Überwachung beenden“                                                                                         |
| plan only (account writes)              | Nur Plan                                   | with „live gehen“ and „An“ for the other states                                                               |
| unlink                                  | Verknüpfung lösen                          |                                                                                                               |
| play (a song someone heard)             | Wiedergabe                                 | „68.400 Wiedergaben“                                                                                          |
| song (in listening figures)             | Song                                       | „2.677 Songs“; „Track“ stays the word for an album’s tracks                                                   |
| most played / loudest year              | Am meisten gehört / lautestes Jahr         | the year with the most hours                                                                                  |
| forgotten favourites                    | Lange nicht gehört                         | played often, but not in the last two years                                                                   |
| missing here                            | Fehlt hier                                 | albums played often that aren’t in the library                                                                |
| on this day {{count}} years ago         | Heute vor {{count}} Jahren                 |                                                                                                               |
| listening history                       | Verlauf                                    | „dein Verlauf“; with Spotify: „Spotify-Verlauf“                                                               |
| Your listening (the page)               | Dein Hörprofil                             |                                                                                                               |
| For you (the menu entry)                | Für dich                                   |                                                                                                               |
| music server                            | Musikserver                                | Navidrome and the like; for members, where its given name isn’t known                                         |
| mix (a playlist Starr makes)            | Mix                                        | der Mix, die Mixe; „Deine Mixe“. The playlist in the app: „Playlist“                                          |
| On repeat / Back then / Your day        | In Dauerschleife / Damals / Dein Tag       | the three kinds of mix                                                                                        |
| Around an artist                        | Rund um einen Künstler                     | the mix; its playlist „Rund um <Name>“                                                                        |
| Not this artist / That was a phase      | Nicht dieser Künstler / Das war eine Phase | what a member tells their mixes about an artist                                                               |
| edition (of a mix); keep it             | Ausgabe; behalten                          | the mix as it was put together once; kept, it is a playlist of its own                                        |
| take back (what one told the mixes)     | zurücknehmen                               | not „zurückziehen“, which is for requests                                                                     |
| edition (of an album)                   | Ausgabe                                    | one release of it: „die wahrscheinlichste Ausgabe“; a sentence never mixes it with the edition of a mix       |
| sorter                                  | Sortierer                                  | Starr’s part that puts delivered files into the music folder                                                  |
| bin (of the sorter)                     | Papierkorb                                 | „in den Papierkorb kommen“, „zurückholen“                                                                     |
| set aside / sent back                   | beiseitelegen / zurückschicken             | files the sorter didn’t use; „zurückgeschickt“ goes to the service that brought them                          |
| delivery                                | Lieferung                                  | what a service brought for an album at one time                                                               |
| music app                               | Musik-App                                  | where members listen to the music server                                                                      |
| scrobbling                              | Scrobbling                                 | a music app reporting what is played; kept in English, as the apps’ settings call it                          |
| download (a file to keep)               | herunterladen                              | the button: „Herunterladen“; „Download“ stays the one a source does                                           |
| stop (an import)                        | beenden                                    | „Import beenden“; not „abbrechen“, which would stand beside the dialog’s own „Abbrechen“                      |
| sound analysis                          | Klanganalyse                               | of the library’s tracks; „messen“, „Messwerte“ for its figures                                                |
| loudness                                | Lautheit                                   | the measured one; „Lautstärke“ is what a listener sets                                                        |
