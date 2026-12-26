//! Links into the apps members use on their own devices, beside the web
//! page an "open in" link leads to ([`crate::adapters::item_url`]).
//!
//! An app gets in only with evidence that its link opens a title's page: no
//! link here starts playback, and none carries a server token. Whether an
//! app is installed cannot be found out, so nothing here claims it.

use starr_core::library::{ItemKind, encode_component};

/// An app a title can be opened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    /// Movies and series of any server it reads, by TMDB id.
    Infuse,
    /// Emby's app on iPhone and iPad; its link differs from Android's.
    EmbyIos,
    EmbyAndroid,
    Moonfin,
    Fladder,
    /// Needs the member's own user id on the server.
    Swiftfin,
    Finamp,
    Tempus,
}

/// What a title's app links are built from.
#[derive(Debug, Clone, Copy)]
pub struct AppItem<'a> {
    pub kind: ItemKind,
    pub remote_id: &'a str,
    pub server_id: Option<&'a str>,
    pub tmdb_id: Option<u64>,
    /// The id of the member the link is for on that server, with a linked or
    /// created account. Never another member's.
    pub user_id: Option<&'a str>,
}

/// One app's link to a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLink {
    pub app: App,
    pub url: String,
    /// The same link for browsers on Android, which open the title's web
    /// page instead when the app is missing. Only for apps that run there.
    pub android_url: Option<String>,
}

impl App {
    /// In the order they are offered.
    pub const ALL: [Self; 8] = [
        Self::Infuse,
        Self::EmbyIos,
        Self::EmbyAndroid,
        Self::Moonfin,
        Self::Fladder,
        Self::Swiftfin,
        Self::Finamp,
        Self::Tempus,
    ];

    /// Whether it opens titles of this kind from a service of type `type_id`.
    #[must_use]
    pub fn serves(self, type_id: &str, kind: ItemKind) -> bool {
        let video = matches!(kind, ItemKind::Movie | ItemKind::Series);
        let album = kind == ItemKind::Album;
        match self {
            Self::Infuse => video && matches!(type_id, "jellyfin" | "emby"),
            Self::EmbyIos | Self::EmbyAndroid => video && type_id == "emby",
            Self::Moonfin | Self::Fladder | Self::Swiftfin => video && type_id == "jellyfin",
            Self::Finamp => album && type_id == "jellyfin",
            Self::Tempus => album && type_id == "navidrome",
        }
    }

    /// Whether its links name the member's own user on the server.
    #[must_use]
    pub const fn needs_account(self) -> bool {
        matches!(self, Self::Swiftfin)
    }

    const fn runs_on_android(self) -> bool {
        match self {
            Self::Infuse | Self::EmbyIos | Self::Swiftfin => false,
            Self::EmbyAndroid | Self::Moonfin | Self::Fladder | Self::Finamp | Self::Tempus => true,
        }
    }

    /// Scheme and rest of its link to the item, every id escaped; `None`
    /// while an id it needs is unknown.
    fn target(self, item: &AppItem<'_>) -> Option<(&'static str, String)> {
        let id = encode_component(item.remote_id);
        let server = item.server_id.map(encode_component);
        Some(match self {
            Self::Infuse => {
                let tmdb = item.tmdb_id?;
                let kind = if item.kind == ItemKind::Series {
                    "series"
                } else {
                    "movie"
                };
                ("infuse", format!("{kind}/{tmdb}"))
            }
            Self::EmbyIos => ("emby", format!("items?serverId={}&itemId={id}", server?)),
            Self::EmbyAndroid => ("emby", format!("items/{}/{id}", server?)),
            Self::Moonfin => ("moonfin", format!("item?id={id}")),
            Self::Fladder => ("fladder", format!("details?id={id}")),
            Self::Swiftfin => {
                let user = encode_component(item.user_id?);
                ("swiftfin", format!("{}/{user}/item/{id}", server?))
            }
            Self::Finamp => ("finamp", format!("show/{id}")),
            Self::Tempus => ("tempus", format!("asset/album/{id}")),
        })
    }
}

/// The links of a title's web page `web_url` into the apps that can open it:
/// those that work with the service and whose ids are all known.
#[must_use]
pub fn links(type_id: &str, item: &AppItem<'_>, web_url: &str) -> Vec<AppLink> {
    App::ALL
        .into_iter()
        .filter(|app| app.serves(type_id, item.kind))
        .filter_map(|app| {
            let (scheme, rest) = app.target(item)?;
            let android_url = app.runs_on_android().then(|| {
                format!(
                    "intent://{rest}#Intent;scheme={scheme};S.browser_fallback_url={};end",
                    encode_component(web_url)
                )
            });
            Some(AppLink {
                app,
                url: format!("{scheme}://{rest}"),
                android_url,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEB: &str = "https://watch.example.com/web/#/details?id=1&serverId=2";

    /// Ids that would break out of their place if they were not escaped.
    fn odd(kind: ItemKind) -> AppItem<'static> {
        AppItem {
            kind,
            remote_id: "a/b c&d#;e",
            server_id: Some("s/1?x"),
            tmdb_id: Some(27205),
            user_id: Some("u/2#"),
        }
    }

    fn urls(type_id: &str, item: &AppItem<'_>) -> Vec<(App, String)> {
        links(type_id, item, WEB)
            .into_iter()
            .map(|l| (l.app, l.url))
            .collect()
    }

    #[test]
    fn every_app_has_its_link_with_escaped_ids() {
        let id = "a%2Fb%20c%26d%23%3Be";
        let jellyfin = |infuse: &str| {
            vec![
                (App::Infuse, infuse.to_owned()),
                (App::Moonfin, format!("moonfin://item?id={id}")),
                (App::Fladder, format!("fladder://details?id={id}")),
                (
                    App::Swiftfin,
                    format!("swiftfin://s%2F1%3Fx/u%2F2%23/item/{id}"),
                ),
            ]
        };
        let emby = |infuse: &str| {
            vec![
                (App::Infuse, infuse.to_owned()),
                (
                    App::EmbyIos,
                    format!("emby://items?serverId=s%2F1%3Fx&itemId={id}"),
                ),
                (App::EmbyAndroid, format!("emby://items/s%2F1%3Fx/{id}")),
            ]
        };
        for (type_id, kind, expected) in [
            (
                "jellyfin",
                ItemKind::Movie,
                jellyfin("infuse://movie/27205"),
            ),
            (
                "jellyfin",
                ItemKind::Series,
                jellyfin("infuse://series/27205"),
            ),
            (
                "jellyfin",
                ItemKind::Album,
                vec![(App::Finamp, format!("finamp://show/{id}"))],
            ),
            ("emby", ItemKind::Movie, emby("infuse://movie/27205")),
            ("emby", ItemKind::Series, emby("infuse://series/27205")),
            (
                "navidrome",
                ItemKind::Album,
                vec![(App::Tempus, format!("tempus://asset/album/{id}"))],
            ),
            // No app is known to open these at the title.
            ("emby", ItemKind::Album, vec![]),
            ("navidrome", ItemKind::Movie, vec![]),
            ("audiobookshelf", ItemKind::Podcast, vec![]),
            ("radarr", ItemKind::Movie, vec![]),
        ] {
            assert_eq!(urls(type_id, &odd(kind)), expected, "{type_id} {kind:?}");
        }
    }

    #[test]
    fn a_missing_id_leaves_out_the_apps_that_need_it() {
        let item = odd(ItemKind::Movie);
        let apps = |type_id, item: AppItem<'_>| -> Vec<App> {
            urls(type_id, &item).into_iter().map(|(a, _)| a).collect()
        };
        let no_tmdb = AppItem {
            tmdb_id: None,
            ..item
        };
        assert_eq!(
            apps("jellyfin", no_tmdb),
            [App::Moonfin, App::Fladder, App::Swiftfin]
        );
        let no_account = AppItem {
            user_id: None,
            ..item
        };
        assert_eq!(
            apps("jellyfin", no_account),
            [App::Infuse, App::Moonfin, App::Fladder]
        );
        let no_server = AppItem {
            server_id: None,
            ..item
        };
        assert_eq!(
            apps("jellyfin", no_server),
            [App::Infuse, App::Moonfin, App::Fladder]
        );
        assert_eq!(apps("emby", no_server), [App::Infuse]);
    }

    /// The web page is the fallback, escaped so that it cannot end the
    /// intent or add to it; apps that do not run on Android have none.
    #[test]
    fn android_links_fall_back_to_the_web_page() {
        let android = |type_id, kind, app| {
            links(
                type_id,
                &odd(kind),
                "https://w.example.com/#!/item?id=1;end",
            )
            .into_iter()
            .find(|l| l.app == app)
            .unwrap()
            .android_url
        };
        let end =
            "S.browser_fallback_url=https%3A%2F%2Fw.example.com%2F%23%21%2Fitem%3Fid%3D1%3Bend;end";
        let id = "a%2Fb%20c%26d%23%3Be";
        for (type_id, kind, app, start) in [
            (
                "emby",
                ItemKind::Movie,
                App::EmbyAndroid,
                format!("intent://items/s%2F1%3Fx/{id}#Intent;scheme=emby;"),
            ),
            (
                "jellyfin",
                ItemKind::Movie,
                App::Moonfin,
                format!("intent://item?id={id}#Intent;scheme=moonfin;"),
            ),
            (
                "jellyfin",
                ItemKind::Series,
                App::Fladder,
                format!("intent://details?id={id}#Intent;scheme=fladder;"),
            ),
            (
                "jellyfin",
                ItemKind::Album,
                App::Finamp,
                format!("intent://show/{id}#Intent;scheme=finamp;"),
            ),
            (
                "navidrome",
                ItemKind::Album,
                App::Tempus,
                format!("intent://asset/album/{id}#Intent;scheme=tempus;"),
            ),
        ] {
            assert_eq!(
                android(type_id, kind, app).as_deref(),
                Some(format!("{start}{end}").as_str())
            );
        }
        for (type_id, app) in [
            ("jellyfin", App::Infuse),
            ("jellyfin", App::Swiftfin),
            ("emby", App::EmbyIos),
        ] {
            assert_eq!(android(type_id, ItemKind::Movie, app), None, "{app:?}");
        }
    }
}
