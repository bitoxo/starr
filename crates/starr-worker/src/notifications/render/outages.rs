//! Services that stopped working or work again: what every language needs,
//! and the English words. Error codes become sentences here; the raw error
//! never leaves Starr. Private services are counted, not named.

use chrono::{DateTime, Utc};
use starr_core::notifications::{NotifiedService, Payload};

use super::clean;

/// The earliest time any of `services` began to fail.
pub(super) fn earliest(services: &[NotifiedService]) -> Option<DateTime<Utc>> {
    services.iter().filter_map(since).min()
}

/// Since when `service` fails.
pub(super) fn since(service: &NotifiedService) -> Option<DateTime<Utc>> {
    let raw = service.since.as_deref()?;
    let at = DateTime::parse_from_rfc3339(raw).ok()?;
    Some(at.with_timezone(&Utc))
}

/// " since 25 Dec, 14:05 UTC": Starr knows no time zone of the admins.
fn english_since(at: Option<DateTime<Utc>>) -> String {
    at.map_or_else(String::new, |at| {
        format!(" since {} UTC", at.format("%-d %b, %H:%M"))
    })
}

fn english_reason(code: &str) -> &'static str {
    match code {
        "transient" => "Starr cannot reach it.",
        "credentials_invalid" => "It rejects the stored API key or login.",
        "key_not_admin" => "The stored API key does not belong to an admin there.",
        "key_rights_missing" => "The user of the stored API key lacks rights there.",
        "version_unsupported" => "Its version is older than Starr supports.",
        "not_found" => "Nothing answers at the stored address.",
        "rejected" => "It refuses Starr's requests.",
        "credentials_unreadable" => {
            "Starr's secret key changed, so its API key or login has to be entered again."
        }
        "catalog_key_unavailable" => "Starr's worker has no web key to open the stored token.",
        "adapter_unknown" => "This version of Starr does not support it.",
        _ => "It answers in an unexpected way.",
    }
}

/// Headline and body of `service_failing` in English.
pub(super) fn failing(payload: &Payload) -> (String, String) {
    let services = &payload.services;
    if payload.is_private() {
        let since = english_since(earliest(services));
        return match services.len() {
            0 | 1 => (
                "A service is not working".to_owned(),
                format!(
                    "A service in a private category has not worked{since}. Details are in Starr."
                ),
            ),
            n => (
                format!("{n} services are not working"),
                format!(
                    "{n} services in a private category have not worked{since}. Details are in Starr."
                ),
            ),
        };
    }
    match services.as_slice() {
        [] => (
            "A service is not working".to_owned(),
            format!("{} is not working.", super::display_title(payload)),
        ),
        [one] => {
            let name = clean(&one.name);
            let body = format!("{name} has not worked{}.", english_since(since(one)));
            (format!("{name} is not working"), with_reason(body, one))
        }
        many => {
            let lines: Vec<String> = many
                .iter()
                .map(|s| {
                    let line = format!(
                        "{}: not working{}.",
                        clean(&s.name),
                        english_since(since(s))
                    );
                    with_reason(line, s)
                })
                .collect();
            (
                format!("{} services are not working", many.len()),
                lines.join("\n"),
            )
        }
    }
}

fn with_reason(text: String, service: &NotifiedService) -> String {
    match service.error.as_deref() {
        Some(code) => format!("{text} {}", english_reason(code)),
        None => text,
    }
}

/// Headline and body of `service_recovered` in English.
pub(super) fn recovered(payload: &Payload) -> (String, String) {
    let n = payload.services.len();
    let headline = match payload.services.as_slice() {
        [one] if !payload.is_private() => format!("{} works again", clean(&one.name)),
        [] | [_] => "A service works again".to_owned(),
        _ => format!("{n} services work again"),
    };
    let body = match (payload.is_private(), n) {
        (true, 0 | 1) => "A service in a private category works again.".to_owned(),
        (true, _) => format!("{n} services in a private category work again."),
        (false, _) => format!("Working again: {}.", names(payload)),
    };
    (headline, body)
}

/// The services by name: "Radarr, Sonarr".
pub(super) fn names(payload: &Payload) -> String {
    if payload.services.is_empty() {
        return super::display_title(payload);
    }
    let names: Vec<String> = payload.services.iter().map(|s| clean(&s.name)).collect();
    names.join(", ")
}
