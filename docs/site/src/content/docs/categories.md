---
title: Categories
description: What a category is, how to offer one to your members, and what to do when Discover or requests stay closed.
---

A category is one kind of media: Movies, Series, Music, Podcasts or Audiobooks. For each of them you decide which services do the work, what Discover shows, and which members may use it. This page explains the parts, and what to do when one is missing.

You find them under **Settings**, each on a page of its own (up to 0.16.0 under **Media stack → Categories**). The optional [adult category](/private-category/) is off by default, and you allow it member by member.

## What a category is made of

| Part | What it does | Where you set it |
| --- | --- | --- |
| **Catalog** | Fills Discover, the search and the details, for example TMDB | Tab **Services** |
| **Source** | Gets the approved requests, for example Radarr | Tab **Services**; profile and folder in the tab **Source** |
| **Open in** | The media servers and libraries where members find what is there | Tab **Services** |
| **Relevance** | Narrows down Discover | Tab **Discover** |
| **Quota** | How much each member may request | Tab **Quota**, see [Set a quota](/members/#set-a-quota) |

[Services and versions](/services/#what-each-category-needs) lists which service fits which category. Audiobooks have only **Open in**: they can't be requested, but Starr manages who sees them.

If a category has several catalogs, members see the one marked **Default**, or for music the one with priority 1. There is only one source. **Switch** sends new requests to another one; open requests finish where they started, and a new request for the same title joins them there. If the former source no longer works, remove it under **Services**: its open requests fail, and **Submit again** sends them to the new one. **From 0.17.0** music also works [without Lidarr](/music-without-lidarr/), with Starr as the source. The page of Music asks three questions instead of having tabs: who may request, who brings the albums, and in which quality. The rest is below, under **More settings**.

## Offer a category to members

You need the services connected under **Services**.

1. Open the category and turn on **Offer … to members**.
2. In the tab **Services**, add a catalog and a source.
3. In the tab **Discover**, select **Save and turn on Discover**. You can leave every field as it is.
4. In the tab **Source**, choose what the source needs, such as a quality profile and a root folder, and select **Save source settings**.
5. [Allow the category](/members/#change-what-a-member-may-request) for each member. Members you already have don't get it by themselves.

**You see** "Discover ready" at the top, and no "Requests closed".

The [quick start](/quick-start/#open-the-category-movies) shows this step by step for movies. [Movies and series](/movies-and-series/), [Music](/music/) and [Podcasts](/podcasts/) have the rest.

## Choose the libraries

Under **Open in**, add a media server, select **Choose libraries**, and save with **Save libraries**. Your choice does two things:

- Starr looks there for what you already have, and links to it. The link needs the **Public URL** of the server under **Services**.
- On servers where [account writes are live](/accounts/#go-live), members who have the category see exactly these libraries.

On one server, a library belongs to one category. If you add a library to the server later, no account Starr manages gets it until you assign it. The **Inbox** then shows "Library without category". Choose the category and select **Assign**, or select **Belongs to none**.

**If it goes wrong:** with no library chosen, Starr counts everything on the server that no other category uses as available, and creates no account there for members with this category: under **People → Accounts** they stand at "waits for libraries".

## Links into your members' apps

**From 0.17.0** members can choose [an app of their own](/using-starr/#open-titles-in-your-own-app) for "Open in", such as Infuse or Finamp. You don't have to set anything up beyond the **Public URL**. Good to know:

- Where an app can't open a title, the button leads to the web page. Infuse needs the title's TMDB ID. Swiftfin needs the member's Jellyfin account to be linked to Starr, or created by it.
- No link starts playback or contains a password or token. The link for Swiftfin contains the member's user ID on the Jellyfin server; only that member gets it.
- The official Jellyfin and Audiobookshelf apps, Symfonium and Arpeggi are not offered: they had no link to a title that we could find (December 2026).

## Narrow down Discover

The tab **Discover** has the filters. For movies and series they are languages, regions, streaming services and genres to hide; for music, release types; for podcasts, the country. They apply to every member. Search always finds everything, except that the country also decides which podcasts it finds.

**Trending** follows only the original languages and the hidden genres. Trending music isn't filtered.

## Let trailers play in Starr

**Trailer** on a movie or series is a link to YouTube. **From 0.17.0** the trailer can play right there instead, in YouTube's player. This is off by default.

Under **Settings → Movies** or **Series**, open the tab **Discover** and turn on **Play trailers in the detail view**. It applies to both categories and every member.

**You see** "Trailers now play in the detail view".

**If it goes wrong:** pages that were already open need a reload. If your reverse proxy sets a `Content-Security-Policy` of its own, [it must allow YouTube's player too](/reverse-proxy/#headers-your-proxy-adds).

Before you turn it on:

- Nothing is loaded from YouTube before a member selects **Trailer**. From then on their browser contacts YouTube and Google, which see the member's IP address and the address of your Starr.
- Starr uses YouTube's privacy-enhanced address (`www.youtube-nocookie.com`). By YouTube's description the view then isn't used to personalize what someone sees there. It does not mean that nothing is collected.
- Informing your members is up to you. While it is on, their profile has a short note under **Preferences**.
- [YouTube's rules](https://developers.google.com/youtube/terms/developer-policies) also ask that users agree before they use the player, and that every video is looked up for whether it is made for kids. Starr does neither.
- [YouTube's Terms of Service](https://www.youtube.com/t/terms) and [Google's Privacy Policy](https://policies.google.com/privacy) apply.

Some videos don't play on other sites, for example those with an age limit; the link to YouTube stands beside the player. Starr picks the trailer in the language of your movie and series data, else an English one.

## Discover stays closed

Members see "Discover is still being set up", or the category is missing for them. The top of the category's page says why:

- **"Switched off"**: turn on **Offer … to members**.
- **"Needs a catalog"**: add one in the tab **Services**.
- **"Discover waits for a saved relevance"**: open the tab **Discover** and select **Save and turn on Discover**. This has to be done once, even if you change nothing. If you remove a catalog, its settings are gone, and a new one has to be saved again.
- **"Needs MusicBrainz"**: music goes by MusicBrainz IDs, also if members search in Deezer. Connect [MusicBrainz](/music/#1-connect-musicbrainz).

If the page says "Discover ready" and a member still sees nothing of it, the category isn't allowed for this member. A member without any category sees "The sky is still dark".

## Requests stay closed

Members can look, but read "Requests in this category aren't open yet." On the category's page you see "Requests closed", and the **Inbox** lists the category under **Fix**. Go through this list:

1. **Is there a source?** Add one in the tab **Services**.
2. **Are the source's settings saved?** In the tab **Source**, for music under **Which quality?**, every list needs a choice: quality profile and root folder; for Lidarr also a metadata profile; for podcasts a library and a folder. If a list is empty, create what is missing in the service and select **Read again**.
3. **For music: does it say "Needs MusicBrainz"?** Connect [MusicBrainz](/music/#1-connect-musicbrainz); requests need its IDs.
4. **Did it work before?** Starr closes requests when a chosen profile or folder no longer exists, for example after you entered the address of another Radarr. Choose again and save.

Requests that members already made stay.

## Turn a category off, or take it apart

Turning off **Offer … to members** hides the category from everybody. Open requests stay, and what is already with the source goes on. Turning it on again brings back Discover and requests as they were.

:::caution
On a media server where account writes are live, this also changes accounts. Members lose the libraries of this category there. An account whose member has no other category on that server is turned off. The same happens when you take the category from a single member, remove libraries from it, or remove the server from **Open in**.

Navidrome has no off switch, so Starr sets a random password there: the member's old one is gone for good. To look at the changes first, select **Pause writes** under **People → Accounts** before you turn off the category. [Accounts on your servers](/accounts/#pause-and-resume) says how to go on.
:::

What removing a single part does:

- **The catalog:** its Discover settings are deleted. Without any catalog, members can't discover, search or request.
- **The source:** requests close. What it already got, it finishes. The settings stay in case you add it again.
- **A server under "Open in":** Starr forgets which libraries you chose. If another category still uses the server and account writes are live, members lose the libraries of this one there, and accounts without another category are turned off. If no category uses the server any more, Starr stops changing accounts there and leaves them as they are.
