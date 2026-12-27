---
title: Podcasts
description: Let members request podcasts, with Audiobookshelf as the server and Apple's directory for finding them.
---

This page takes you to the first requested podcast. Members find podcasts in Apple's directory, and Audiobookshelf downloads and plays them. It also says what Starr does with audiobooks.

## What you need

- **Audiobookshelf** with a podcast library. Version 2.26 works; run 2.38.0 or later, which fixes access-control bugs.
- **A user and an API key for Starr**, with [all the rights it needs](/services/#audiobookshelf).
- **Apple Podcasts directory** needs no account and no key.

## Set it up

### 1. Connect both services

1. Under **Media stack → Services**, select **Add service** and connect **Audiobookshelf**. Enter the **Public URL** too: members open podcasts there.
2. Select **Go to libraries**, choose **Podcasts**, assign your podcast library to it and select **Save libraries**.
3. Add the **Apple Podcasts directory**. The address is filled in.

**You see** both under Services as "Connected".

**If it goes wrong:** "The key's user cannot see everything" means that the user in Audiobookshelf lacks a library, tags or explicit content.

### 2. Turn on the category

1. Open **Media stack → Categories → Podcasts** and turn on **Offer Podcasts to members**.
2. In the tab **Services**, add Apple Podcasts under **Add a catalog**, and Audiobookshelf under **Set the source**.
3. In the tab **Discover**, choose the **Country**, then select **Save and turn on Discover**. The country decides the chart and what the search finds.

**You see** "Discover ready" and "Requests closed" at the top.

### 3. Open requests

In the tab **Source**, choose the **Podcast library** and the **Folder**, then select **Save source settings**.

**You see** "Requests closed" disappear.

:::note
Up to 0.16.0 this tab says "Podcast requests follow in a later version." That line is wrong: Starr adds podcasts as described here.
:::

### 4. Request the first podcast

1. Allow **Podcasts** for a member, in the invitation or [on the member's page](/members/#change-what-a-member-may-request).
2. As the member, open a podcast and select **Request podcast**.
3. If it needs your approval, approve it in the **Inbox**.

**You see** the podcast in Audiobookshelf, in a folder of its own, with automatic downloads on.

**If it goes wrong:** the Inbox shows the reason under **Fix**. A podcast that Apple lists without a feed can't be added.

## What happens after that

- Audiobookshelf downloads the newest episode, then new ones as they come out. Members don't have to follow a podcast.
- Audiobookshelf turns automatic downloads off by itself when it fails to read a feed several times. Starr then tells you once at the bell, and wherever you get "A download failed". Turn them on again in Audiobookshelf. If the podcast never got an episode, its request fails and stands in the Inbox.
- How many episodes to keep is up to you, in Audiobookshelf. [Starr never deletes any](/what-starr-touches/#podcasts-and-playlists-without-going-live).
- Starr adds podcasts even while the server is **Plan only** for accounts. To stop that, pause podcasts in the column **Writes** under **Media stack → Services**.
- Members' new accounts don't see podcasts marked explicit until you allow it in Audiobookshelf.

## Audiobooks

Starr doesn't show audiobooks to members, and they can't be requested. What the category does: it [manages who sees which audiobook library](/accounts/) in Audiobookshelf.

Turn on **Media stack → Categories → Audiobooks**, add Audiobookshelf there, and select **Choose libraries**. Then allow **Audiobooks** for your members.

You can [vote for audiobook requests](https://github.com/bitoxo/starr/issues/68).
