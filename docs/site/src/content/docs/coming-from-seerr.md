---
title: Coming from Seerr
description: How Starr compares with Seerr, and how to try it beside Seerr and switch without losing accounts.
---

Seerr (formerly Overseerr and Jellyseerr) is mature and does things Starr doesn't. This page compares the two and shows how to switch. They can run side by side for as long as you like.

## Compare

| | Seerr | Starr |
| --- | --- | --- |
| Movies and series | Yes | Yes |
| Music | No | Yes: MusicBrainz, with Lidarr or without (**from 0.17.0**) |
| Podcasts | No | Yes, with Audiobookshelf |
| Optional adult category | No | Yes, off by default |
| Media servers | Plex, Jellyfin or Emby, one at a time | Jellyfin and Emby, several of each; Navidrome and Audiobookshelf |
| Plex | Yes, with requests from the Plex watchlist | No, and [not planned](https://github.com/bitoxo/starr#roadmap) |
| Accounts on media servers | Imports the users that exist | Creates and manages them, once you let it |
| New seasons and releases | One setting per Sonarr server: monitor new seasons or not | Each member follows series and artists |
| Several Radarr or Sonarr | A default one, and for example a 4K one, chosen per request | One per category gets the requests; no choice per request |
| Quotas | A request over the quota is refused | It waits for your approval |
| Sign-in | With the media server account, or a local one | With a Starr account; [no single sign-on](https://github.com/bitoxo/starr#faq) |
| Notifications | Many services, web push among them | Email, Discord, webhook |
| Languages | 37 | English, German |
| Database | SQLite or PostgreSQL | SQLite |
| License and age | MIT, years old, many contributors | GPL-3.0, since November 2026, one maintainer |

Seerr's column comes from its README, documentation and source code, version 3.5.2, on December 27, 2026. Is something wrong? [Tell me](https://github.com/bitoxo/starr/issues/new?template=bug_report.yml).

## Before you switch

- **Requests aren't imported.** Starr doesn't know who requested what in Seerr. Open requests have to be made again.
- **What you have is recognized.** Starr reads your media servers and shows titles there as available. It [deletes nothing](/what-starr-touches/) in Radarr or Sonarr.
- **Members get a Starr account.** They can't sign in to Starr with their Jellyfin or Emby account.

## Switch

### 1. Start Starr beside Seerr

Follow the [quick start](/quick-start/). Use the Radarr you already have. Nothing in Seerr changes.

### 2. Connect the rest

1. Add Sonarr and [set up series](/movies-and-series/).
2. Add your media server and [assign its libraries](/jellyfin-and-emby/).

**You see**, as a member, **There** (before 0.17.0 **Available**) on titles you have.

**If it goes wrong:** Starr goes by IDs, and reads the libraries every hour. See [How Starr recognizes a title](/jellyfin-and-emby/#how-starr-recognizes-a-title).

### 3. Invite your people

[Create an invitation](/members/#invite-somebody) for each person. Under **Existing accounts**, choose the account this person already has on each server. It is linked when they accept, and keeps its password.

**You see** the person under **People → Members** once they joined.

**If it goes wrong:** for somebody who joined without that, link the account under **Media stack → Accounts**.

### 4. Go live, if Starr should manage accounts

:::caution
Once a server is live, a linked account sees **only** the libraries of its member's categories, even if it saw everything before. If the member has no category there, it is turned off; on Navidrome its old password is then lost.
:::

1. Allow each member the categories they should keep, under **People → Members**.
2. Under **Media stack → Accounts**, look at the plan of a server. Accounts you don't assign to a member stay as they are.
3. [Go live](/accounts/#go-live), one server at a time.

You can leave out this step: requests work without it.

### 5. Offer one password

Linked accounts keep their old password. Members change that themselves under **My services**, with **Use my Starr password here**.

### 6. Retire Seerr

Ask your members to request again what is still open. Then turn off Seerr, so that nobody requests in two places.
