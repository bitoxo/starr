//! Rendering notifications for channels outside Starr: the content arrives
//! structured and is turned into text only here, with channel-correct
//! escaping of every foreign value (titles, reasons, usernames),
//! structure-aware truncation, and no titles of adult content. Links point
//! at `STARR_PUBLIC_URL`; nothing is loaded from other hosts.
//!
//! Every shipped UI language has its words here: English in this file,
//! the others in a submodule each. Emails speak the recipient's language;
//! Discord speaks the instance's content language when Starr ships it as
//! a UI language, webhooks English.

use std::fmt::Write as _;

use serde_json::{Value, json};
use starr_core::language::Language;
use starr_core::notifications::{NotificationKind, Payload};
use starr_core::quotas::OverQuota;
use url::Url;

mod german;
mod outages;

/// Longest title or reason shown, in characters.
const MAX_FIELD_CHARS: usize = 300;
/// Discord limits (embed title 256, description 4096).
const DISCORD_TITLE_CHARS: usize = 256;
const DISCORD_DESCRIPTION_CHARS: usize = 4096;
/// Polaris gold, the one accent (`docs/design`), as Discord embed color.
const POLARIS: u32 = 0x00F3_C46B;

/// One notification as words: a headline and a sentence or two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// Subject line / embed title.
    pub headline: String,
    /// Plain-text body (no markup).
    pub body: String,
    /// Where to look in Starr, if the public URL is known.
    pub link: Option<Url>,
    /// The language of the words, which an email's own words follow.
    pub language: Language,
    /// An announcement: written by an admin, not by Starr.
    pub announced: Option<Announced>,
}

/// What only an announcement has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announced {
    /// The link the admin gave with it.
    pub link: Option<String>,
}

/// An email: subject, plain text and a simple HTML alternative.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Email {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Cut `text` to at most `max` characters, ending with an ellipsis when cut.
fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Control characters (newlines in a title) would break subject lines and
/// layouts; they become spaces.
fn flat(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.trim().to_owned()
}

/// [`flat`], and not too long.
fn clean(text: &str) -> String {
    truncate(&flat(text), MAX_FIELD_CHARS)
}

/// The title as channels outside Starr may show it.
fn display_title(payload: &Payload) -> String {
    if !payload.title_shareable() {
        return "a title in a private category".to_owned();
    }
    let mut out = clean(&payload.title);
    if let Some(year) = payload.year {
        let _ = write!(out, " ({year})");
    }
    match payload.seasons.as_slice() {
        [] => {}
        [one] => {
            let _ = write!(out, ", season {one}");
        }
        many => {
            let list: Vec<String> = many.iter().map(u32::to_string).collect();
            let _ = write!(out, ", seasons {}", list.join(", "));
        }
    }
    out
}

fn link(public_url: Option<&Url>, kind: NotificationKind) -> Option<Url> {
    let path = match kind {
        NotificationKind::ApprovalPending
        | NotificationKind::AccountPrivileged
        | NotificationKind::AccountLocked => "admin/needs-you",
        NotificationKind::AcquisitionFailed | NotificationKind::ImportBlocked => "admin/requests",
        NotificationKind::ServiceFailing | NotificationKind::ServiceRecovered => {
            "admin/media/services"
        }
        NotificationKind::AccountActivate => "services",
        NotificationKind::SpotifyReminder => "for-you/listening",
        // It is listed there, beside the switch for these emails.
        NotificationKind::Announcement => "profile/notifications",
        _ => "requests",
    };
    public_url.and_then(|base| {
        let mut base = base.clone();
        if !base.path().ends_with('/') {
            let p = format!("{}/", base.path());
            base.set_path(&p);
        }
        base.join(path).ok()
    })
}

/// The reason as channels may show it: it may name the title (an admin's
/// words, a service's error), so a private one only points to Starr.
fn shown_reason(payload: &Payload) -> Option<String> {
    if payload.title_shareable() {
        payload.reason.as_deref().map(clean)
    } else {
        payload
            .reason
            .as_ref()
            .map(|_| "details are in Starr".to_owned())
    }
}

/// Verb, followed unit and followed thing of a category: music and
/// podcasts are listened to, music's follows are artists bringing releases
/// (an album, EP or single; podcasts have no follows of Starr's own).
fn wording(category: &str) -> (&'static str, &'static str, &'static str) {
    match category {
        "music" => ("listen to", "release", "artist"),
        "podcasts" => ("listen to", "episode", "podcast"),
        _ => ("watch", "season", "series"),
    }
}

/// Headline and body of what a follow did: requested something new, or
/// found more than the weekly cap allows. A private one names nothing.
fn follow_text(
    kind: NotificationKind,
    title: &str,
    private: bool,
    payload: &Payload,
) -> (String, String) {
    let (_, unit, followed) = wording(&payload.category);
    let label = payload.label.as_deref().filter(|_| !private).map(clean);
    match (kind, private) {
        (NotificationKind::FollowCapped, true) => (
            "More new titles than your weekly limit".to_owned(),
            "A follow in a private category has more new scenes than your weekly limit. \
             Open Starr to request them yourself."
                .to_owned(),
        ),
        // A label follow names its label.
        (NotificationKind::FollowCapped, false) => (
            "More new titles than your weekly limit".to_owned(),
            format!(
                "{title} has more new titles than your weekly limit. Open Starr to request them yourself."
            ),
        ),
        (_, true) => (
            "New title requested".to_owned(),
            format!("Starr requested {title} for you, because you follow it."),
        ),
        (_, false) => (
            format!("New {unit} requested"),
            match label {
                Some(label) => format!(
                    "Starr requested {title} for you, because it is new on the label {label}, \
                     which you follow."
                ),
                None => {
                    format!("Starr requested {title} for you, because you follow the {followed}.")
                }
            },
        ),
    }
}

/// Headline and body of a notification in `language`, in plain text.
#[must_use]
pub fn render(
    kind: NotificationKind,
    payload: &Payload,
    public_url: Option<&Url>,
    language: Language,
) -> Rendered {
    let (headline, body) = match language {
        Language::English => english(kind, payload),
        Language::German => german::render(kind, payload),
    };
    Rendered {
        headline,
        body,
        link: link(public_url, kind),
        language,
        announced: None,
    }
}

/// An announcement in the admin's own words; only what is around them
/// speaks `language`.
#[must_use]
pub fn announcement(
    title: &str,
    text: &str,
    link_with_it: Option<&str>,
    public_url: Option<&Url>,
    language: Language,
) -> Rendered {
    // Checked when it was sent; a subject line takes no chances.
    let body: Vec<String> = text.lines().map(flat).collect();
    Rendered {
        headline: clean(title),
        body: body.join("\n"),
        link: link(public_url, NotificationKind::Announcement),
        language,
        announced: Some(Announced {
            link: link_with_it.map(str::to_owned),
        }),
    }
}

/// For an announcement without its text; emails carry it, see [`announcement`].
fn news(title: &str) -> (String, String) {
    (
        "News from your admins".to_owned(),
        format!("Read in Starr: {title}"),
    )
}

/// Headline and body in English.
fn english(kind: NotificationKind, payload: &Payload) -> (String, String) {
    let full = payload;
    let title = display_title(payload);
    let reason = shown_reason(payload);
    // A private notification names nothing outside Starr: no title,
    // year, seasons, reason or member; only kind and category.
    let private = payload.is_private();
    let shown: std::borrow::Cow<'_, Payload> = if private {
        std::borrow::Cow::Owned(payload.neutral())
    } else {
        std::borrow::Cow::Borrowed(payload)
    };
    let payload: &Payload = &shown;
    let (verb, _, _) = wording(&payload.category);
    let (headline, body) = match kind {
        NotificationKind::RequestApproved => (
            "Request approved".to_owned(),
            format!("Your request for {title} was approved. There is nothing left for you to do."),
        ),
        NotificationKind::RequestRejected => (
            "Request declined".to_owned(),
            match reason {
                Some(reason) => format!("Your request for {title} was declined. Reason: {reason}"),
                None => format!("Your request for {title} was declined."),
            },
        ),
        NotificationKind::RequestRevoked => (
            "Request revoked".to_owned(),
            match reason {
                Some(reason) => {
                    format!("An admin revoked your request for {title}. Reason: {reason}")
                }
                None => format!("An admin revoked your request for {title}."),
            },
        ),
        NotificationKind::RequestPartiallyAvailable => (
            format!("Partly ready to {verb}"),
            format!("The first part of {title} is ready to {verb}. The rest follows."),
        ),
        NotificationKind::RequestAvailable => (
            format!("Ready to {verb}"),
            format!("{title} is ready to {verb}."),
        ),
        NotificationKind::FollowRequested | NotificationKind::FollowCapped => {
            follow_text(kind, &title, private, payload)
        }
        NotificationKind::AccountActivate => (
            "Activate your account".to_owned(),
            format!(
                "Starr needs your password once to set up your account in {title}. Open My services and activate it."
            ),
        ),
        NotificationKind::SpotifyReminder => (
            "Has Spotify sent your file?".to_owned(),
            format!(
                "You asked {title} for your listening history. If the file has come, upload it in Starr. If not, give it a little longer: it can take up to 30 days."
            ),
        ),
        NotificationKind::Announcement => news(&title),
        NotificationKind::RequestFailed => (
            "Request stuck".to_owned(),
            format!("Something went wrong with {title}. An admin has been told."),
        ),
        NotificationKind::ApprovalPending => (
            "Needs you: approval".to_owned(),
            approval_text(payload, &title),
        ),
        NotificationKind::AcquisitionFailed => (
            "Acquisition failed".to_owned(),
            match reason {
                Some(reason) => format!("Fetching {title} failed: {reason}"),
                None => format!("Fetching {title} failed."),
            },
        ),
        NotificationKind::ImportBlocked => (
            "Import blocked".to_owned(),
            match reason {
                Some(reason) => {
                    format!("{title} is downloaded, but the source does not import it: {reason}")
                }
                None => format!("{title} is downloaded, but the source does not import it."),
            },
        ),
        NotificationKind::AccountPrivileged => (
            "Needs you: account with admin rights".to_owned(),
            format!(
                "{} has administrator rights in {title} now. Starr keeps its hands off that account until you look.",
                member_or_someone(payload)
            ),
        ),
        NotificationKind::AccountLocked => (
            "Account locked".to_owned(),
            format!(
                "{title} locked the account of {} after failed sign-ins. Starr never lifts that; unlock it in {title} if it is fine.",
                member_or_someone(payload)
            ),
        ),
        // Private services are counted, so these need the full payload.
        NotificationKind::ServiceFailing => outages::failing(full),
        NotificationKind::ServiceRecovered => outages::recovered(full),
    };
    (headline, body)
}

/// Who asked for what, and why it waits when the member's quota held it.
fn approval_text(payload: &Payload, title: &str) -> String {
    let (waits, whose) = match payload.member.as_deref().map(clean) {
        Some(member) => (
            format!("{member} asked for {title}. It waits for your approval"),
            "their",
        ),
        None => (
            format!("A request for {title} waits for your approval"),
            "the member's",
        ),
    };
    match payload.quota {
        Some(quota) => format!(
            "{waits}: over {whose} request quota, {}.",
            english_usage(quota)
        ),
        None => format!("{waits}."),
    }
}

/// "5 of 5 in the last 7 days".
fn english_usage(quota: OverQuota) -> String {
    let OverQuota { used, limit, days } = quota;
    match days {
        1 => format!("{used} of {limit} in the last 24 hours"),
        _ => format!("{used} of {limit} in the last {days} days"),
    }
}

fn member_or_someone(payload: &Payload) -> String {
    payload
        .member
        .as_deref()
        .map_or_else(|| "A member".to_owned(), clean)
}

/// The test message of a channel, in `language`.
#[must_use]
pub fn test_message(public_url: Option<&Url>, language: Language) -> Rendered {
    let (headline, body) = match language {
        Language::English => (
            "Test from Starr",
            "This channel works. Notifications will arrive here.",
        ),
        Language::German => german::TEST_MESSAGE,
    };
    Rendered {
        headline: headline.to_owned(),
        body: body.to_owned(),
        link: public_url.cloned(),
        language,
        announced: None,
    }
}

/// The fixed words around an email: the link label, and the footer in
/// plain text and HTML.
struct EmailWords {
    open: &'static str,
    text_footer: &'static str,
    html_footer: &'static str,
}

fn email_words(language: Language, announced: bool) -> EmailWords {
    match (language, announced) {
        // The one kind that comes unasked: the footer says how to stop it.
        (Language::English, true) => EmailWords {
            open: "Open Starr",
            text_footer: "Starr. An admin sent you this announcement. You can switch announcements by email off in your profile, under Notifications.",
            html_footer: "An admin sent you this announcement. You can switch announcements by email off in your Starr profile, under Notifications.",
        },
        (Language::English, false) => EmailWords {
            open: "Open Starr",
            text_footer: "Starr. You can change which emails you get in your profile.",
            html_footer: "You can change which emails you get in your Starr profile.",
        },
        (Language::German, true) => german::ANNOUNCEMENT_WORDS,
        (Language::German, false) => german::EMAIL_WORDS,
    }
}

/// Escape text for HTML element content and attribute values.
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// An email in the Nachtaufnahme look: night ground, starlight text, one
/// Polaris-gold link. Inline styles only, no images, no foreign hosts.
/// The link and footer speak the language of `rendered`.
#[must_use]
pub fn email(rendered: &Rendered) -> Email {
    let words = email_words(rendered.language, rendered.announced.is_some());
    let given = rendered.announced.as_ref().and_then(|a| a.link.as_deref());
    let subject = format!("Starr · {}", rendered.headline);
    let mut text = format!("{}\n\n{}\n", rendered.headline, rendered.body);
    if let Some(given) = given {
        let _ = writeln!(text, "\n{given}");
    }
    if let Some(link) = &rendered.link {
        let _ = writeln!(text, "\n{}: {link}", words.open);
    }
    let _ = writeln!(text, "\n—\n{}", words.text_footer);
    let button = rendered.link.as_ref().map_or_else(String::new, |link| {
        format!(
            "<p style=\"margin:28px 0 0\"><a href=\"{}\" style=\"display:inline-block;padding:10px 20px;border-radius:999px;background:#F3C46B;color:#1D1505;font-weight:600;text-decoration:none\">{}</a></p>",
            html_escape(link.as_str()),
            html_escape(words.open),
        )
    });
    // The address itself, so everybody sees where it leads.
    let given = given.map_or_else(String::new, |given| {
        format!(
            "<p style=\"margin:16px 0 0;overflow-wrap:anywhere\"><a href=\"{0}\" style=\"color:#E9EDF2\">{0}</a></p>",
            html_escape(given),
        )
    });
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{subject}</title></head>\
<body style=\"margin:0;padding:0;background:#0B0F15\">\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"background:#0B0F15\"><tr><td align=\"center\" style=\"padding:32px 16px\">\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" style=\"max-width:520px;background:#121821;border:1px solid #263042;border-radius:16px\"><tr><td style=\"padding:28px 28px 32px;font-family:'Instrument Sans',Helvetica,Arial,sans-serif;color:#E9EDF2;font-size:15px;line-height:1.55\">\
<p style=\"margin:0 0 20px;font-weight:800;font-size:18px;letter-spacing:-0.03em;color:#E9EDF2\">starr</p>\
<h1 style=\"margin:0 0 12px;font-size:21px;line-height:1.3;font-weight:700;color:#E9EDF2;overflow-wrap:anywhere\">{headline}</h1>\
<p style=\"margin:0;color:#9AA6B8;overflow-wrap:anywhere\">{body}</p>{given}{button}\
</td></tr></table>\
<p style=\"margin:20px 0 0;font-family:Helvetica,Arial,sans-serif;font-size:12px;color:#7E8BA1\">{footer}</p>\
</td></tr></table></body></html>",
        subject = html_escape(&subject),
        headline = html_escape(&rendered.headline),
        body = html_escape(&rendered.body).replace('\n', "<br>"),
        footer = html_escape(words.html_footer),
    );
    Email {
        subject,
        text,
        html,
    }
}

/// Escape Discord markdown so foreign text shows literally.
fn discord_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '*'
                | '_'
                | '~'
                | '`'
                | '|'
                | '>'
                | '#'
                | '['
                | ']'
                | '('
                | ')'
                | '-'
                | '<'
                | '@'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A Discord webhook message: one embed, mentions disabled.
#[must_use]
pub fn discord(rendered: &Rendered) -> Value {
    let mut embed = json!({
        "title": truncate(&discord_escape(&rendered.headline), DISCORD_TITLE_CHARS),
        "description": truncate(&discord_escape(&rendered.body), DISCORD_DESCRIPTION_CHARS),
        "color": POLARIS,
    });
    if let Some(link) = &rendered.link {
        embed["url"] = Value::String(link.to_string());
    }
    json!({
        "username": "Starr",
        "embeds": [embed],
        // Nobody gets pinged by a title like "@everyone".
        "allowed_mentions": { "parse": [] },
    })
}

/// What a webhook calls a private category: the receiver learns that
/// it is private, not which one.
const PRIVATE_CATEGORY: &str = "private";

/// A generic webhook body: the structured event plus the rendered text.
#[must_use]
pub fn webhook(
    kind: Option<NotificationKind>,
    payload: Option<&Payload>,
    rendered: &Rendered,
    created_at: &str,
) -> Value {
    let mut data = payload.map_or(Value::Null, |p| {
        // Private: only kind, category and ids, and the category named
        // `private`.
        let shown = if p.is_private() {
            Payload {
                category: PRIVATE_CATEGORY.to_owned(),
                ..p.neutral()
            }
        } else {
            p.clone()
        };
        serde_json::to_value(shown).unwrap_or(Value::Null)
    });
    if let Value::Object(map) = &mut data
        && map.get("title").and_then(Value::as_str) == Some("")
    {
        map.remove("title");
    }
    json!({
        "event": kind.map_or("test", NotificationKind::as_str),
        "createdAt": created_at,
        "headline": rendered.headline,
        "text": rendered.body,
        "url": rendered.link.as_ref().map(Url::as_str),
        "data": data,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use starr_core::notifications::NotifiedService;

    use super::*;

    fn payload(title: &str) -> Payload {
        Payload {
            title: title.to_owned(),
            year: Some(1999),
            category: "movies".into(),
            request_id: Some(7),
            ..Payload::default()
        }
    }

    fn public() -> Url {
        Url::parse("https://starr.example.org/base").unwrap()
    }

    #[test]
    fn every_kind_renders_with_title_and_link() {
        for kind in NotificationKind::ALL {
            let r = render(
                kind,
                &payload("The Matrix"),
                Some(&public()),
                Language::English,
            );
            assert!(r.body.contains("The Matrix (1999)"), "{kind:?}: {}", r.body);
            assert!(r.headline.len() > 3, "{kind:?}");
            assert!(
                r.link
                    .as_ref()
                    .unwrap()
                    .as_str()
                    .starts_with("https://starr.example.org/base/"),
                "{kind:?}"
            );
        }
        let r = render(
            NotificationKind::RequestAvailable,
            &payload("X"),
            None,
            Language::English,
        );
        assert_eq!(r.link, None);
    }

    #[test]
    fn seasons_reasons_and_members_are_named() {
        let mut p = payload("Dark");
        p.seasons = vec![1, 2];
        p.reason = Some("not in 4K".into());
        p.member = Some("mia".into());
        let rejected = render(
            NotificationKind::RequestRejected,
            &p,
            None,
            Language::English,
        );
        assert_eq!(
            rejected.body,
            "Your request for Dark (1999), seasons 1, 2 was declined. Reason: not in 4K"
        );
        let pending = render(
            NotificationKind::ApprovalPending,
            &p,
            None,
            Language::English,
        );
        assert!(pending.body.starts_with("mia asked for Dark"));
        let revoked = render(
            NotificationKind::RequestRevoked,
            &p,
            None,
            Language::English,
        );
        assert_eq!(
            revoked.body,
            "An admin revoked your request for Dark (1999), seasons 1, 2. Reason: not in 4K"
        );
    }

    #[test]
    fn music_is_ready_to_listen_to() {
        let mut p = payload("Radiohead – OK Computer");
        p.year = Some(1997);
        p.category = "music".into();
        let ready = render(
            NotificationKind::RequestAvailable,
            &p,
            None,
            Language::English,
        );
        assert_eq!(ready.headline, "Ready to listen to");
        assert_eq!(
            ready.body,
            "Radiohead – OK Computer (1997) is ready to listen to."
        );
        let partly = render(
            NotificationKind::RequestPartiallyAvailable,
            &p,
            None,
            Language::English,
        );
        assert_eq!(partly.headline, "Partly ready to listen to");
        let movie = render(
            NotificationKind::RequestAvailable,
            &payload("Heat"),
            None,
            Language::English,
        );
        assert_eq!(movie.headline, "Ready to watch");
    }

    #[test]
    fn podcasts_are_ready_to_listen_to() {
        let mut p = payload("Placeholder Show");
        p.year = None;
        p.category = "podcasts".into();
        let ready = render(
            NotificationKind::RequestAvailable,
            &p,
            None,
            Language::English,
        );
        assert_eq!(ready.headline, "Ready to listen to");
        assert_eq!(ready.body, "Placeholder Show is ready to listen to.");
    }

    #[test]
    fn a_followed_artist_brings_a_new_release() {
        let mut p = payload("Radiohead – Next Album");
        p.year = Some(2027);
        p.category = "music".into();
        let found = render(
            NotificationKind::FollowRequested,
            &p,
            None,
            Language::English,
        );
        assert_eq!(found.headline, "New release requested");
        assert_eq!(
            found.body,
            "Starr requested Radiohead – Next Album (2027) for you, because you follow the artist."
        );
        // A label follow's release names the label it is new on.
        p.label = Some("Nordlicht Records".into());
        let on_label = render(
            NotificationKind::FollowRequested,
            &p,
            None,
            Language::English,
        );
        assert_eq!(on_label.headline, "New release requested");
        assert_eq!(
            on_label.body,
            "Starr requested Radiohead – Next Album (2027) for you, because it is new on the label \
             Nordlicht Records, which you follow."
        );
        let series = render(
            NotificationKind::FollowRequested,
            &payload("Dark"),
            None,
            Language::English,
        );
        assert_eq!(series.headline, "New season requested");
        assert!(series.body.ends_with("because you follow the series."));
    }

    #[test]
    fn adult_titles_are_not_named() {
        let mut p = payload("Secret Title");
        p.category = "adult".into();
        p.reason = Some("Secret Title is not wanted here".into());
        for kind in NotificationKind::ALL {
            let r = render(kind, &p, None, Language::English);
            assert!(!r.body.contains("Secret Title"), "{kind:?}");
            let body = webhook(Some(kind), Some(&p), &r, "t");
            assert!(!body.to_string().contains("Secret Title"), "{kind:?}");
            assert!(
                !discord(&r).to_string().contains("Secret Title"),
                "{kind:?}"
            );
            assert!(!email(&r).html.contains("Secret Title"), "{kind:?}");
        }
        let rejected = render(
            NotificationKind::RequestRejected,
            &p,
            None,
            Language::English,
        );
        assert!(rejected.body.contains("details are in Starr"));
    }

    /// For every kind of an adult notification, the email (subject, text,
    /// HTML), the Discord embed and the webhook JSON carry no title, name,
    /// year, seasons, reason, member, image or `StashDB` UUID; links never
    /// point at a title.
    #[test]
    fn adult_notifications_are_neutral_on_every_channel() {
        const UUID: &str = "7f3c1a52-0d4e-4b8a-9c61-2a5e8f9b0c11";
        let p = Payload {
            title: format!("Scene A by Performer P stashdb:{UUID}"),
            year: Some(1987),
            category: "adult".into(),
            request_id: Some(7),
            acquisition_id: Some(9),
            seasons: vec![4711],
            reason: Some("Studio S refused".into()),
            member: Some("ada-the-member".into()),
            // "4711" is a marker below: the usage is not named either.
            quota: Some(OverQuota {
                used: 4711,
                limit: 999,
                days: 365,
            }),
            label: Some("Label L".into()),
            services: vec![NotifiedService {
                name: "Service Q".into(),
                error: Some("transient".into()),
                since: Some("2026-12-25T14:05:00.000Z".into()),
            }],
            announcement_id: None,
        };
        let markers = [
            "Service Q",
            "transient",
            "reach",
            "Scene A",
            "Label L",
            "Performer P",
            "Studio S",
            "1987",
            "4711",
            "ada-the-member",
            UUID,
            "stashdb",
            "/images/",
            // The category itself is `private` outside Starr.
            "adult",
        ];
        for kind in NotificationKind::ALL {
            let r = render(kind, &p, Some(&public()), Language::English);
            let mail = email(&r);
            let structured = webhook(Some(kind), Some(&p), &r, "t");
            assert_eq!(structured["data"]["category"], "private", "{kind:?}");
            let webhook = structured.to_string();
            let discord = discord(&r).to_string();
            for text in [
                &r.headline,
                &r.body,
                &mail.subject,
                &mail.text,
                &mail.html,
                &webhook,
                &discord,
            ] {
                for marker in markers {
                    assert!(!text.contains(marker), "{kind:?} names {marker}: {text}");
                }
            }
            let link = r.link.unwrap();
            assert!(
                [
                    "/base/requests",
                    "/base/admin/needs-you",
                    "/base/admin/requests",
                    "/base/services",
                    "/base/admin/media/services",
                    "/base/for-you/listening",
                    "/base/profile/notifications"
                ]
                .contains(&link.path()),
                "{kind:?}: {link}"
            );
        }
        // Members are told where to look, without a deep link.
        let ready = render(
            NotificationKind::RequestAvailable,
            &p,
            Some(&public()),
            Language::English,
        );
        assert_eq!(ready.link.unwrap().path(), "/base/requests");
        let followed = render(
            NotificationKind::FollowRequested,
            &p,
            None,
            Language::English,
        );
        assert!(!followed.body.contains("series"), "{}", followed.body);
        // The weekly cap, worded as members see it.
        let capped = render(
            NotificationKind::FollowCapped,
            &p,
            Some(&public()),
            Language::English,
        );
        assert_eq!(
            capped.body,
            "A follow in a private category has more new scenes than your weekly limit. \
             Open Starr to request them yourself."
        );
        assert_eq!(capped.link.unwrap().path(), "/base/requests");
    }

    /// Hostile titles stay text in every channel.
    #[test]
    fn hostile_titles_are_escaped_and_truncated() {
        let hostile = "<b>Bold</b> `code` @everyone **x** \"q\" 🎬\nnext";
        let r = render(
            NotificationKind::RequestAvailable,
            &payload(hostile),
            Some(&public()),
            Language::English,
        );
        assert!(!r.body.contains('\n'), "control characters become spaces");

        let mail = email(&r);
        assert!(!mail.html.contains("<b>Bold"));
        assert!(mail.html.contains("&lt;b&gt;Bold&lt;/b&gt;"));
        assert!(mail.html.contains("&quot;q&quot;"));
        assert!(mail.html.contains("🎬"));
        assert!(
            mail.text.contains("<b>Bold</b>"),
            "plain text stays literal"
        );
        assert!(!mail.subject.contains('\n'));
        assert!(
            !mail.html.contains("http://"),
            "no foreign or insecure hosts"
        );
        assert!(!mail.html.contains("<img"));

        let d = discord(&r);
        let description = d["embeds"][0]["description"].as_str().unwrap();
        assert!(description.contains("\\`code\\`"));
        assert!(description.contains("\\@everyone"));
        assert!(description.contains("\\*\\*x\\*\\*"));
        assert_eq!(d["allowed_mentions"]["parse"], json!([]));

        let long = "x".repeat(10_000);
        let r = render(
            NotificationKind::RequestAvailable,
            &payload(&long),
            None,
            Language::English,
        );
        assert!(r.body.chars().count() < 400);
        let d = discord(&Rendered {
            headline: long.clone(),
            body: long,
            link: None,
            language: Language::English,
            announced: None,
        });
        let title = d["embeds"][0]["title"].as_str().unwrap();
        assert_eq!(title.chars().count(), DISCORD_TITLE_CHARS);
        assert!(title.ends_with('…'));
    }

    /// Whatever an admin writes stays text: escaped in HTML, one line in
    /// the subject, and the link shows its own address.
    #[test]
    fn an_announcement_is_plain_text_in_the_readers_frame() {
        let long = "x".repeat(400);
        let rendered = |language| {
            announcement(
                "<b>Down</b>\r\nBcc: evil@example.org",
                &format!("On <i>Sunday</i> & Monday.\n\n{long}"),
                Some("https://example.org/?a=1&b=\"2\""),
                Some(&public()),
                language,
            )
        };
        let mail = email(&rendered(Language::English));
        assert_eq!(mail.subject, "Starr · <b>Down</b>  Bcc: evil@example.org");
        assert!(!mail.html.contains("<b>") && !mail.html.contains("<i>"));
        assert!(
            mail.html
                .contains("On &lt;i&gt;Sunday&lt;/i&gt; &amp; Monday.<br><br>xxx")
        );
        assert!(mail.html.contains(&long), "a long line is not cut");
        let href = "https://example.org/?a=1&amp;b=&quot;2&quot;";
        assert!(mail.html.contains(&format!("href=\"{href}\"")));
        assert!(mail.html.contains(&format!(">{href}</a>")));
        assert!(mail.text.contains("\nhttps://example.org/?a=1&b=\"2\"\n"));
        assert!(
            mail.text
                .contains("Open Starr: https://starr.example.org/base/profile/notifications")
        );
        for body in [&mail.text, &mail.html] {
            assert!(body.contains("switch announcements by email off"));
        }
        let german = email(&rendered(Language::German));
        for body in [&german.text, &german.html] {
            assert!(body.contains("On ") && body.contains("Monday."));
            assert!(body.contains("Mitteilungen per E-Mail kannst du"));
            assert!(body.contains("ausschalten"));
        }
    }

    #[test]
    fn blocked_imports_carry_the_sources_message_except_for_adult_titles() {
        let mut p = payload("The Matrix");
        p.acquisition_id = Some(3);
        p.reason = Some("Not an upgrade for existing movie file(s)".into());
        let r = render(
            NotificationKind::ImportBlocked,
            &p,
            Some(&public()),
            Language::English,
        );
        assert_eq!(r.headline, "Import blocked");
        assert_eq!(
            r.body,
            "The Matrix (1999) is downloaded, but the source does not import it: \
             Not an upgrade for existing movie file(s)"
        );
        assert_eq!(
            r.link.as_ref().unwrap().as_str(),
            "https://starr.example.org/base/admin/requests"
        );
        let body = webhook(Some(NotificationKind::ImportBlocked), Some(&p), &r, "t");
        assert_eq!(body["event"], "import_blocked");
        assert_eq!(body["data"]["acquisitionId"], 3);
        let mail = email(&r);
        assert_eq!(mail.subject, "Starr · Import blocked");
        let d = discord(&r);
        assert_eq!(d["allowed_mentions"]["parse"], json!([]));

        // The source's message names the release, so the title too.
        p.category = "adult".into();
        p.reason = Some("Secret.Title.2024.1080p not imported".into());
        let r = render(NotificationKind::ImportBlocked, &p, None, Language::English);
        assert!(!r.body.contains("Secret"), "{}", r.body);
        assert!(r.body.contains("details are in Starr"));
    }

    /// Words that only English output has; German may keep names
    /// (Starr, Admin, Import) but none of these.
    const ENGLISH_WORDS: [&str; 24] = [
        "Your",
        "your",
        " the ",
        " is ",
        " was ",
        " for ",
        "request",
        "Request",
        "ready",
        "Ready",
        "Open Starr",
        "watch",
        "listen",
        "because",
        "details are",
        "a title",
        "season",
        "Needs you",
        "failed",
        "blocked",
        "locked",
        "rights",
        "change which",
        "This channel",
    ];

    fn assert_german(text: &str, what: &str) {
        for word in ENGLISH_WORDS {
            assert!(!text.contains(word), "{what}: English {word:?} in {text}");
        }
    }

    fn payloads() -> Vec<Payload> {
        let mut named = payload("Dark");
        named.seasons = vec![1, 2];
        named.reason = Some("nicht in 4K".into());
        named.member = Some("mia".into());
        let mut music = payload("Radiohead – OK Computer");
        music.category = "music".into();
        let mut podcast = payload("Placeholder Show");
        podcast.category = "podcasts".into();
        let mut account = payload("Jellyfin");
        account.year = None;
        account.category = "account".into();
        let mut private = payload("Secret Title");
        private.category = "adult".into();
        private.reason = Some("Secret Title fehlt".into());
        let mut bare = payload("Heat");
        bare.year = None;
        vec![named, music, podcast, account, private, bare]
    }

    /// Parity: every kind and the test message render in every shipped
    /// language, as an email with its own words.
    #[test]
    fn every_kind_renders_in_every_language() {
        for language in Language::ALL {
            for p in payloads() {
                for kind in NotificationKind::ALL {
                    let r = render(kind, &p, Some(&public()), language);
                    assert!(
                        !r.headline.is_empty() && !r.body.is_empty(),
                        "{language:?} {kind:?}"
                    );
                    let english = render(kind, &p, Some(&public()), Language::English);
                    assert_eq!(r.link, english.link, "{language:?} {kind:?}");
                    let mail = email(&r);
                    if language != Language::English {
                        assert_ne!(r.headline, english.headline, "{language:?} {kind:?}");
                        assert_ne!(r.body, english.body, "{language:?} {kind:?}");
                    }
                    if language == Language::German {
                        let what = format!("{kind:?} {}", p.category);
                        assert_german(&r.headline, &what);
                        assert_german(&r.body, &what);
                        assert_german(&mail.subject, &what);
                        // The link's path is English (`/requests`).
                        let link = r.link.as_ref().map_or("", Url::as_str);
                        assert_german(&mail.text.replace(link, ""), &what);
                        assert!(mail.html.contains("Starr öffnen"), "{what}");
                        assert!(mail.html.contains("deinem Starr-Profil"), "{what}");
                    }
                }
            }
            let test = test_message(Some(&public()), language);
            assert!(!test.headline.is_empty() && !test.body.is_empty());
            if language == Language::German {
                assert_german(&test.body, "test");
                assert_german(&email(&test).text, "test");
            }
        }
    }

    #[test]
    fn a_waiting_approval_says_when_the_quota_held_it() {
        let mut p = payload("Dark");
        p.member = Some("mia".into());
        p.quota = Some(OverQuota {
            used: 5,
            limit: 5,
            days: 7,
        });
        let body = |p: &Payload, language| {
            render(NotificationKind::ApprovalPending, p, None, language).body
        };
        assert_eq!(
            body(&p, Language::English),
            "mia asked for Dark (1999). It waits for your approval: over their request quota, 5 of 5 in the last 7 days."
        );
        assert_eq!(
            body(&p, Language::German),
            "mia hat Dark (1999) angefragt. Die Anfrage wartet auf deine Freigabe: Anfragekontingent überschritten, 5 von 5 in den letzten 7 Tagen."
        );
        p.quota = Some(OverQuota {
            used: 3,
            limit: 1,
            days: 1,
        });
        assert!(
            body(&p, Language::English).ends_with("3 of 1 in the last 24 hours."),
            "{}",
            body(&p, Language::English)
        );
        assert!(
            body(&p, Language::German).ends_with("3 von 1 in den letzten 24 Stunden."),
            "{}",
            body(&p, Language::German)
        );
        // Without a member the sentence still names the quota.
        p.member = None;
        assert_eq!(
            body(&p, Language::English),
            "A request for Dark (1999) waits for your approval: over the member's request quota, 3 of 1 in the last 24 hours."
        );
        assert_eq!(
            body(&p, Language::German),
            "Eine Anfrage für Dark (1999) wartet auf deine Freigabe: Anfragekontingent überschritten, 3 von 1 in den letzten 24 Stunden."
        );
    }

    #[test]
    fn german_names_titles_seasons_reasons_and_members() {
        let [named, music, podcast, account, private, bare] =
            <[Payload; 6]>::try_from(payloads()).unwrap();
        let de = |kind, p: &Payload| render(kind, p, None, Language::German);
        let rejected = de(NotificationKind::RequestRejected, &named);
        assert_eq!(rejected.headline, "Anfrage abgelehnt");
        assert_eq!(
            rejected.body,
            "Deine Anfrage für Dark (1999), Staffeln 1, 2 wurde abgelehnt. Grund: nicht in 4K"
        );
        let mut one = bare.clone();
        one.seasons = vec![3];
        assert_eq!(
            de(NotificationKind::RequestRevoked, &one).body,
            "Ein Admin hat deine Anfrage für Heat, Staffel 3 widerrufen."
        );
        assert_eq!(
            de(NotificationKind::ApprovalPending, &named).body,
            "mia hat Dark (1999), Staffeln 1, 2 angefragt. Die Anfrage wartet auf deine Freigabe."
        );
        let ready = de(NotificationKind::RequestAvailable, &music);
        assert_eq!(ready.headline, "Bereit zum Anhören");
        assert_eq!(
            ready.body,
            "Radiohead – OK Computer (1999) ist bereit zum Anhören."
        );
        assert_eq!(
            de(NotificationKind::RequestPartiallyAvailable, &bare).headline,
            "Teilweise bereit zum Anschauen"
        );
        assert_eq!(
            de(NotificationKind::FollowRequested, &music).headline,
            "Neue Veröffentlichung angefragt"
        );
        assert!(
            de(NotificationKind::FollowRequested, &podcast)
                .body
                .ends_with("weil du dem Podcast folgst.")
        );
        let on_label = Payload {
            label: Some("Nordlicht Records".into()),
            ..music.clone()
        };
        assert_eq!(
            de(NotificationKind::FollowRequested, &on_label).body,
            "Starr hat Radiohead – OK Computer (1999) für dich angefragt, weil es neu auf dem \
             Label Nordlicht Records ist, dem du folgst."
        );
        assert_eq!(
            de(NotificationKind::AccountLocked, &account).body,
            "Jellyfin hat das Konto von einem Mitglied nach fehlgeschlagenen Anmeldungen gesperrt. \
             Starr hebt die Sperre nie auf; entsperre es in Jellyfin, wenn alles in Ordnung ist."
        );
        // A private title becomes a neutral phrase, declined for its place.
        let r = de(NotificationKind::RequestAvailable, &private);
        assert_eq!(
            r.body,
            "Ein Titel in einer privaten Kategorie ist bereit zum Anschauen."
        );
        // A failed acquisition reads as the UI says it: „Download fehlgeschlagen“.
        let r = de(NotificationKind::AcquisitionFailed, &private);
        assert_eq!(r.headline, "Download fehlgeschlagen");
        assert_eq!(
            r.body,
            "Der Download von einem Titel in einer privaten Kategorie ist fehlgeschlagen: \
             Details stehen in Starr"
        );
        assert_eq!(
            de(NotificationKind::AcquisitionFailed, &bare).body,
            "Der Download von Heat ist fehlgeschlagen."
        );
        assert_eq!(
            de(NotificationKind::RequestFailed, &bare).body,
            "Bei Heat gab es Probleme. Ein Admin weiß Bescheid."
        );
        assert_eq!(
            de(NotificationKind::RequestFailed, &private).body,
            "Bei einem Titel in einer privaten Kategorie gab es Probleme. \
             Ein Admin weiß Bescheid."
        );
    }

    /// The privacy, escaping and truncation rules hold in every language.
    #[test]
    fn every_language_keeps_adult_titles_out_and_escapes_hostile_ones() {
        let mut adult = payload("Secret Title");
        adult.category = "adult".into();
        adult.reason = Some("Secret Title refused".into());
        adult.member = Some("ada-the-member".into());
        adult.seasons = vec![4711];
        let hostile = "<b>Bold</b> \"q\" 🎬\nnext";
        for language in Language::ALL {
            for kind in NotificationKind::ALL {
                let r = render(kind, &adult, Some(&public()), language);
                let mail = email(&r);
                for text in [&r.headline, &r.body, &mail.subject, &mail.text, &mail.html] {
                    for marker in ["Secret Title", "ada-the-member", "4711", "1999", "adult"] {
                        assert!(!text.contains(marker), "{language:?} {kind:?}: {text}");
                    }
                }
            }
            let r = render(
                NotificationKind::RequestAvailable,
                &payload(hostile),
                Some(&public()),
                language,
            );
            assert!(!r.body.contains('\n'));
            let mail = email(&r);
            assert!(!mail.html.contains("<b>Bold"), "{language:?}");
            assert!(
                mail.html.contains("&lt;b&gt;Bold&lt;/b&gt;"),
                "{language:?}"
            );
            assert!(mail.html.contains("&quot;q&quot;"), "{language:?}");
            assert!(mail.text.contains("<b>Bold</b>"), "{language:?}");
            let long = render(
                NotificationKind::RequestAvailable,
                &payload(&"x".repeat(10_000)),
                None,
                language,
            );
            assert!(long.body.chars().count() < 400, "{language:?}");
        }
    }

    fn failed(names: &[&str], category: &str) -> Payload {
        Payload {
            title: names.join(", "),
            category: category.to_owned(),
            services: names
                .iter()
                .map(|name| NotifiedService {
                    name: (*name).to_owned(),
                    error: Some("transient".into()),
                    since: Some("2026-12-25T14:05:09.120Z".into()),
                })
                .collect(),
            ..Payload::default()
        }
    }

    #[test]
    fn outages_say_which_service_since_when_and_why() {
        use Language::{English, German};
        let text = |kind, p: &Payload, language| {
            let r = render(kind, p, Some(&public()), language);
            assert_eq!(
                r.link.unwrap().as_str(),
                "https://starr.example.org/base/admin/media/services"
            );
            (r.headline, r.body)
        };
        let said = |headline: &str, body: &str| (headline.to_owned(), body.to_owned());
        let failing = NotificationKind::ServiceFailing;
        let recovered = NotificationKind::ServiceRecovered;

        let one = failed(&["Radarr"], "service");
        assert_eq!(
            text(failing, &one, English),
            said(
                "Radarr is not working",
                "Radarr has not worked since 25 Dec, 14:05 UTC. Starr cannot reach it."
            )
        );
        assert_eq!(
            text(failing, &one, German),
            said(
                "Radarr funktioniert nicht",
                "Der Dienst Radarr funktioniert seit 25.12., 14:05 Uhr (UTC) nicht. \
                 Starr kann ihn nicht erreichen."
            )
        );
        assert_eq!(
            text(recovered, &one, English),
            said("Radarr works again", "Working again: Radarr.")
        );
        assert_eq!(
            text(recovered, &one, German),
            said("Radarr funktioniert wieder", "Wieder in Ordnung: Radarr.")
        );

        let two = failed(&["Radarr", "Sonarr"], "service");
        assert_eq!(
            text(failing, &two, English),
            said(
                "2 services are not working",
                "Radarr: not working since 25 Dec, 14:05 UTC. Starr cannot reach it.\n\
                 Sonarr: not working since 25 Dec, 14:05 UTC. Starr cannot reach it."
            )
        );
        assert_eq!(
            text(recovered, &two, German),
            said(
                "2 Dienste funktionieren wieder",
                "Wieder in Ordnung: Radarr, Sonarr."
            )
        );

        // One line each, in HTML too.
        let mail = email(&render(failing, &two, None, English));
        assert!(mail.html.contains("reach it.<br>Sonarr"), "{}", mail.html);

        let private = failed(&["Secret"], "adult");
        assert_eq!(
            text(failing, &private, English),
            said(
                "A service is not working",
                "A service in a private category has not worked since 25 Dec, 14:05 UTC. \
                 Details are in Starr."
            )
        );
        assert_eq!(
            text(failing, &private, German),
            said(
                "Ein Dienst funktioniert nicht",
                "Ein Dienst in einer privaten Kategorie funktioniert seit 25.12., 14:05 Uhr (UTC) \
                 nicht. Details stehen in Starr."
            )
        );
        assert_eq!(
            text(recovered, &private, German).1,
            "Ein Dienst in einer privaten Kategorie funktioniert wieder."
        );
    }

    #[test]
    fn webhook_carries_the_structured_event() {
        let p = payload("The Matrix");
        let r = render(
            NotificationKind::RequestApproved,
            &p,
            None,
            Language::English,
        );
        let body = webhook(
            Some(NotificationKind::RequestApproved),
            Some(&p),
            &r,
            "2026-11-02T10:00:00.000Z",
        );
        assert_eq!(body["event"], "request_approved");
        assert_eq!(body["data"]["title"], "The Matrix");
        assert_eq!(body["data"]["requestId"], 7);
        let test = webhook(None, None, &test_message(None, Language::English), "t");
        assert_eq!(test["event"], "test");
    }
}
