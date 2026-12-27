---
title: Movies and series
description: Connect TMDB, Radarr and Sonarr, and know what Starr sends them for each request.
---

This page takes you to the first requested season, and says what Starr sends to Radarr and Sonarr. The [quick start](/quick-start/#connect-tmdb-and-radarr) covers movies step by step; series work the same way, with Sonarr.

## What you need

- **TMDB** with a free account. One connection serves both categories.
- **Radarr** 5.0 or later for movies, **Sonarr** 4.0.4 or later for series. Each needs an indexer, a download client and a root folder.

[Services and versions](/services/#address-and-key) says where to find each key and which address to enter.

## Set up series

### 1. Connect TMDB and Sonarr

1. Under **Media stack → Services**, select **Add service** and connect **TMDB**, unless you did that for movies.
2. Add **Sonarr** the same way, with its address and the API key from **Settings → General**.

**You see** "Sonarr is connected". Starr sends nothing there yet.

### 2. Turn on the category

1. Select **Set up Series**, or open **Media stack → Categories → Series**.
2. Turn on **Offer Series to members**.
3. In the tab **Services**, choose TMDB under **Add a catalog** and select **Add**. Then choose Sonarr under **Set the source** and select **Add**.
4. In the tab **Discover**, select **Save and turn on Discover**.

**You see** "Discover ready" and "Requests closed" at the top.

### 3. Choose profile and folder

In the tab **Source**, choose a **Quality profile** and a **Root folder**, then select **Save source settings**.

**You see** "Requests closed" disappear.

**If it goes wrong:** the lists come from Sonarr. Create what is missing there, then select **Read again**.

### 4. Request the first season

1. Allow **Series** for a member, in the invitation or [on the member's page](/members/#change-what-a-member-may-request).
2. As the member, open a series, select **Choose seasons**, tick one and request it.
3. If it needs your approval, approve it in the **Inbox**.

**You see** the series in Sonarr, with only that season monitored.

**If it goes wrong:** a request Sonarr refuses comes back to the **Inbox** under **Fix**. If the series stands in Sonarr and nothing is downloaded, see [Approved, but nothing arrives](/troubleshooting/#approved-but-nothing-arrives).

## What Starr sends

| | Radarr | Sonarr |
| --- | --- | --- |
| From the tab **Source** | Quality profile, root folder, minimum availability | Quality profile, root folder |
| Monitored | The movie | The requested seasons |
| Always | A search | A search, and season folders on |

**Minimum availability** says when Radarr starts looking: **Announced**, **In cinemas** or **Released**.

These settings apply to titles Starr adds. For a title that is already there, Starr [turns on monitoring and searches](/what-starr-touches/#radarr-sonarr-and-lidarr), unless the files are there too. Its profile and folder stay.

## Seasons that come out later

Starr adds a series so that Sonarr doesn't monitor new seasons by itself. Members choose **Follow new seasons** instead. Starr checks once a day and requests a new season in their name once it has an air date, by their usual approval and quota.

A series that was in Sonarr before keeps its own setting for new seasons.

## "This series can't be requested yet."

Sonarr goes by TheTVDB, and TMDB has no TVDB ID for this series. Once somebody adds it on TMDB, the series can be requested.

## A second Radarr or Sonarr

You can connect several, for example one for 4K. Each category sends its requests to one of them. **Switch** in the tab **Services** changes which one, for new requests. Members can't choose.
