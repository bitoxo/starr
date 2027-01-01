//! The German words of notifications (`web/src/locales/de/GLOSSARY.md`:
//! informal „du“, the UI's terms). German declines the neutral phrase that
//! stands in for a private title, so each sentence asks for the case it
//! needs.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use starr_core::notifications::{NotificationKind, NotifiedService, Payload};
use starr_core::quotas::OverQuota;

use super::{EmailWords, clean, outages};

pub(super) const TEST_MESSAGE: (&str, &str) = (
    "Test von Starr",
    "Dieser Kanal funktioniert. Benachrichtigungen kommen hier an.",
);

pub(super) const EMAIL_WORDS: EmailWords = EmailWords {
    open: "Starr öffnen",
    text_footer: "Starr. Welche E-Mails du bekommst, kannst du in deinem Profil ändern.",
    html_footer: "Welche E-Mails du bekommst, kannst du in deinem Starr-Profil ändern.",
};

pub(super) const ANNOUNCEMENT_WORDS: EmailWords = EmailWords {
    open: "Starr öffnen",
    text_footer: "Starr. Ein Admin hat dir diese Mitteilung geschickt. Mitteilungen per E-Mail kannst du in deinem Profil unter „Benachrichtigungen“ ausschalten.",
    html_footer: "Ein Admin hat dir diese Mitteilung geschickt. Mitteilungen per E-Mail kannst du in deinem Starr-Profil unter „Benachrichtigungen“ ausschalten.",
};

/// Where a title or name stands in a sentence.
#[derive(Debug, Clone, Copy)]
enum Slot {
    /// Subject at the start of a sentence.
    Start,
    Accusative,
    Dative,
}

/// The title as channels outside Starr may show it, for `slot`.
fn title(payload: &Payload, slot: Slot) -> String {
    if !payload.title_shareable() {
        return match slot {
            Slot::Start => "Ein Titel in einer privaten Kategorie",
            Slot::Accusative => "einen Titel in einer privaten Kategorie",
            Slot::Dative => "einem Titel in einer privaten Kategorie",
        }
        .to_owned();
    }
    let mut out = clean(&payload.title);
    if let Some(year) = payload.year {
        let _ = write!(out, " ({year})");
    }
    match payload.seasons.as_slice() {
        [] => {}
        [one] => {
            let _ = write!(out, ", Staffel {one}");
        }
        many => {
            let list: Vec<String> = many.iter().map(u32::to_string).collect();
            let _ = write!(out, ", Staffeln {}", list.join(", "));
        }
    }
    out
}

/// The member, or `fallback` („Ein Mitglied“, „einem Mitglied“); nobody
/// is named for a private notification.
fn member(payload: &Payload, fallback: &str) -> String {
    payload
        .member
        .as_deref()
        .filter(|_| payload.title_shareable())
        .map_or_else(|| fallback.to_owned(), clean)
}

/// The reason as channels may show it (see `shown_reason`).
fn reason(payload: &Payload) -> Option<String> {
    if payload.title_shareable() {
        payload.reason.as_deref().map(clean)
    } else {
        payload
            .reason
            .as_ref()
            .map(|_| "Details stehen in Starr".to_owned())
    }
}

/// „5 von 5 in den letzten 7 Tagen“ (one day: „in den letzten 24 Stunden“).
fn usage(quota: OverQuota) -> String {
    let OverQuota { used, limit, days } = quota;
    match days {
        1 => format!("{used} von {limit} in den letzten 24 Stunden"),
        _ => format!("{used} von {limit} in den letzten {days} Tagen"),
    }
}

/// `text`, followed by `: reason` or a full stop.
fn with_reason(text: &str, separator: &str, reason: Option<&str>) -> String {
    match reason {
        Some(reason) => format!("{text}{separator}{reason}"),
        None => format!("{text}."),
    }
}

/// Headline and „ready“ phrase of a category: music and podcasts are
/// listened to.
fn ready(category: &str) -> (&'static str, &'static str) {
    match category {
        "music" | "podcasts" => ("Bereit zum Anhören", "bereit zum Anhören"),
        _ => ("Bereit zum Anschauen", "bereit zum Anschauen"),
    }
}

/// Headline of a followed new unit and the followed thing in the dative.
fn followed(category: &str) -> (&'static str, &'static str) {
    match category {
        "music" => ("Neue Veröffentlichung angefragt", "dem Künstler"),
        "podcasts" => ("Neue Folge angefragt", "dem Podcast"),
        _ => ("Neue Staffel angefragt", "der Serie"),
    }
}

fn follow_text(kind: NotificationKind, payload: &Payload) -> (String, String) {
    let private = payload.is_private();
    let (headline, thing) = followed(&payload.category);
    match (kind, private) {
        (NotificationKind::FollowCapped, true) => (
            "Mehr neue Titel als dein Wochenlimit".to_owned(),
            "Etwas, dem du in einer privaten Kategorie folgst, hat mehr neue Szenen als dein \
             Wochenlimit. Öffne Starr, um sie selbst anzufragen."
                .to_owned(),
        ),
        (NotificationKind::FollowCapped, false) => (
            "Mehr neue Titel als dein Wochenlimit".to_owned(),
            format!(
                "{} hat mehr neue Titel als dein Wochenlimit. Öffne Starr, um sie selbst anzufragen.",
                title(payload, Slot::Start)
            ),
        ),
        (_, true) => (
            "Neuer Titel angefragt".to_owned(),
            format!(
                "Starr hat {} für dich angefragt, weil du dort etwas folgst.",
                title(payload, Slot::Accusative)
            ),
        ),
        (_, false) => (
            headline.to_owned(),
            match payload.label.as_deref() {
                Some(label) => format!(
                    "Starr hat {} für dich angefragt, weil es neu auf dem Label {} ist, dem du \
                     folgst.",
                    title(payload, Slot::Accusative),
                    clean(label)
                ),
                None => format!(
                    "Starr hat {} für dich angefragt, weil du {thing} folgst.",
                    title(payload, Slot::Accusative)
                ),
            },
        ),
    }
}

/// Headline and body of a notification in German. (The parity test
/// proves every kind is worded by one of the two halves.)
pub(super) fn render(kind: NotificationKind, payload: &Payload) -> (String, String) {
    let reason = reason(payload);
    let reason = reason.as_deref();
    member_text(kind, payload, reason)
        .or_else(|| admin_text(kind, payload, reason))
        .unwrap_or_default()
}

/// Headline and body of the kinds members get.
fn member_text(
    kind: NotificationKind,
    payload: &Payload,
    reason: Option<&str>,
) -> Option<(String, String)> {
    let acc = || title(payload, Slot::Accusative);
    let dat = || title(payload, Slot::Dative);
    let start = || title(payload, Slot::Start);
    let (ready_headline, ready_phrase) = ready(&payload.category);
    Some(match kind {
        NotificationKind::RequestApproved => (
            "Anfrage freigegeben".to_owned(),
            format!(
                "Deine Anfrage für {} wurde freigegeben. Für dich ist nichts weiter zu tun.",
                acc()
            ),
        ),
        NotificationKind::RequestRejected => (
            "Anfrage abgelehnt".to_owned(),
            with_reason(
                &format!("Deine Anfrage für {} wurde abgelehnt", acc()),
                ". Grund: ",
                reason,
            ),
        ),
        NotificationKind::RequestRevoked => (
            "Anfrage widerrufen".to_owned(),
            with_reason(
                &format!("Ein Admin hat deine Anfrage für {} widerrufen", acc()),
                ". Grund: ",
                reason,
            ),
        ),
        NotificationKind::RequestPartiallyAvailable => (
            format!("Teilweise {ready_phrase}"),
            format!(
                "Der erste Teil von {} ist {ready_phrase}. Der Rest folgt.",
                dat()
            ),
        ),
        NotificationKind::RequestAvailable => (
            ready_headline.to_owned(),
            format!("{} ist {ready_phrase}.", start()),
        ),
        NotificationKind::FollowRequested | NotificationKind::FollowCapped => {
            follow_text(kind, payload)
        }
        NotificationKind::AccountActivate => (
            "Aktiviere dein Konto".to_owned(),
            format!(
                "Starr braucht einmal dein Passwort, um dein Konto in {} einzurichten. Öffne „Meine Dienste“ und aktiviere es.",
                dat()
            ),
        ),
        NotificationKind::SpotifyReminder => (
            "Hat Spotify deine Datei geschickt?".to_owned(),
            format!(
                "Du hast deinen Verlauf bei {} angefordert. Ist die Datei da, lade sie in Starr hoch. Wenn nicht, warte noch ein wenig: Es kann bis zu 30 Tage dauern.",
                dat()
            ),
        ),
        NotificationKind::Announcement => (
            "Neues von deinen Admins".to_owned(),
            format!("Lies es in Starr: {}", start()),
        ),
        NotificationKind::RequestFailed => (
            "Anfrage hängt fest".to_owned(),
            format!("Bei {} gab es Probleme. Ein Admin weiß Bescheid.", dat()),
        ),
        NotificationKind::ApprovalPending
        | NotificationKind::AcquisitionFailed
        | NotificationKind::ImportBlocked
        | NotificationKind::AccountPrivileged
        | NotificationKind::AccountLocked
        | NotificationKind::ServiceFailing
        | NotificationKind::ServiceRecovered => return None,
    })
}

/// Headline and body of the admin kinds.
fn admin_text(
    kind: NotificationKind,
    payload: &Payload,
    reason: Option<&str>,
) -> Option<(String, String)> {
    let acc = || title(payload, Slot::Accusative);
    let dat = || title(payload, Slot::Dative);
    let start = || title(payload, Slot::Start);
    let shareable = payload.title_shareable();
    Some(match kind {
        NotificationKind::ApprovalPending => ("Wartet auf dich: Freigabe".to_owned(), {
            let waits = match payload.member.as_deref().filter(|_| shareable) {
                Some(member) => format!(
                    "{} hat {} angefragt. Die Anfrage wartet auf deine Freigabe",
                    clean(member),
                    acc()
                ),
                None => format!("Eine Anfrage für {} wartet auf deine Freigabe", acc()),
            };
            // A private one names nothing beyond kind and category.
            match payload.quota.filter(|_| shareable) {
                Some(quota) => format!(
                    "{waits}: Anfragekontingent überschritten, {}.",
                    usage(quota)
                ),
                None => format!("{waits}."),
            }
        }),
        NotificationKind::AcquisitionFailed => (
            "Download fehlgeschlagen".to_owned(),
            with_reason(
                &format!("Der Download von {} ist fehlgeschlagen", dat()),
                ": ",
                reason,
            ),
        ),
        NotificationKind::ImportBlocked => (
            "Import blockiert".to_owned(),
            with_reason(
                &format!(
                    "{} ist heruntergeladen, aber der Import bei der Quelle ist blockiert",
                    start()
                ),
                ": ",
                reason,
            ),
        ),
        NotificationKind::AccountPrivileged => (
            "Wartet auf dich: Konto mit Admin-Rechten".to_owned(),
            format!(
                "{} hat in {} jetzt Admin-Rechte. Starr lässt die Finger von diesem Konto, bis du es dir angesehen hast.",
                member(payload, "Ein Mitglied"),
                dat()
            ),
        ),
        NotificationKind::AccountLocked => (
            "Konto gesperrt".to_owned(),
            format!(
                "{} hat das Konto von {} nach fehlgeschlagenen Anmeldungen gesperrt. Starr hebt die Sperre nie auf; entsperre es in {}, wenn alles in Ordnung ist.",
                start(),
                member(payload, "einem Mitglied"),
                dat()
            ),
        ),
        NotificationKind::ServiceFailing => services_failing(payload),
        NotificationKind::ServiceRecovered => services_recovered(payload),
        _ => return None,
    })
}

/// „ seit 25.12., 14:05 Uhr (UTC)“.
fn since(at: Option<DateTime<Utc>>) -> String {
    at.map_or_else(String::new, |at| {
        format!(" seit {} Uhr (UTC)", at.format("%-d.%-m., %H:%M"))
    })
}

/// Why a service does not work, from its error code.
fn service_reason(code: &str) -> &'static str {
    match code {
        "transient" => "Starr kann ihn nicht erreichen.",
        "credentials_invalid" => "Er lehnt den gespeicherten API-Schlüssel oder die Anmeldung ab.",
        "key_not_admin" => "Der gespeicherte API-Schlüssel gehört dort keinem Admin.",
        "key_rights_missing" => "Dem Benutzer des gespeicherten API-Schlüssels fehlen dort Rechte.",
        "version_unsupported" => "Seine Version ist älter, als Starr unterstützt.",
        "not_found" => "Unter der gespeicherten Adresse antwortet nichts.",
        "rejected" => "Er verweigert die Anfragen von Starr.",
        "credentials_unreadable" => {
            "Der geheime Schlüssel von Starr hat sich geändert, gib den API-Schlüssel oder die Anmeldung des Dienstes neu ein."
        }
        "catalog_key_unavailable" => {
            "Dem Worker von Starr fehlt der Web-Schlüssel für den gespeicherten Token."
        }
        "adapter_unknown" => "Diese Starr-Version unterstützt ihn nicht.",
        _ => "Er antwortet unerwartet.",
    }
}

/// „Der Dienst Radarr funktioniert seit … nicht. Starr kann ihn …“
fn failing_line(service: &NotifiedService) -> String {
    let line = format!(
        "Der Dienst {} funktioniert{} nicht.",
        clean(&service.name),
        since(outages::since(service))
    );
    match service.error.as_deref() {
        Some(code) => format!("{line} {}", service_reason(code)),
        None => line,
    }
}

fn services_failing(payload: &Payload) -> (String, String) {
    let services = &payload.services;
    let headline = match services.as_slice() {
        [one] if !payload.is_private() => format!("{} funktioniert nicht", clean(&one.name)),
        [] | [_] => "Ein Dienst funktioniert nicht".to_owned(),
        many => format!("{} Dienste funktionieren nicht", many.len()),
    };
    let body = if payload.is_private() {
        let since = since(outages::earliest(services));
        let what = match services.len() {
            0 | 1 => "Ein Dienst in einer privaten Kategorie funktioniert".to_owned(),
            n => format!("{n} Dienste in einer privaten Kategorie funktionieren"),
        };
        format!("{what}{since} nicht. Details stehen in Starr.")
    } else if services.is_empty() {
        format!(
            "Der Dienst {} funktioniert nicht.",
            title(payload, Slot::Start)
        )
    } else {
        let lines: Vec<String> = services.iter().map(failing_line).collect();
        lines.join("\n")
    };
    (headline, body)
}

fn services_recovered(payload: &Payload) -> (String, String) {
    let n = payload.services.len();
    let headline = match payload.services.as_slice() {
        [one] if !payload.is_private() => format!("{} funktioniert wieder", clean(&one.name)),
        [] | [_] => "Ein Dienst funktioniert wieder".to_owned(),
        _ => format!("{n} Dienste funktionieren wieder"),
    };
    let body = match (payload.is_private(), n) {
        (true, 0 | 1) => "Ein Dienst in einer privaten Kategorie funktioniert wieder.".to_owned(),
        (true, _) => format!("{n} Dienste in einer privaten Kategorie funktionieren wieder."),
        (false, 0) => format!("Wieder in Ordnung: {}.", title(payload, Slot::Start)),
        (false, _) => format!("Wieder in Ordnung: {}.", outages::names(payload)),
    };
    (headline, body)
}
