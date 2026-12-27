---
title: Private category
description: The optional category for adult content. What turning it on means, who sees it, and what is deleted when you turn it off.
---

Starr has an optional category for adult content, called **Private**. It is off by default, and this page is for the admin who considers turning it on. Members you don't allow see nothing of it.

## What you need

- **Whisparr** 3.1.0.2088 or later. Version 2 is not supported.
- **StashDB**, with your own API key, from an account that can only read and vote. Starr refuses a key that can do more.

[Services and versions](/services/#address-and-key) says where to find the keys.

## Turn it on

1. Connect both under **Media stack → Services**.
2. Open **Media stack → Categories → Private** and turn on **Offer Private to members**.
3. Read the **Operator statement** (below). If all of it is true, tick **I confirm all three** and select **Switch on**.
4. In the tab **Services**, add StashDB as catalog and Whisparr as source.
5. In the tab **Source**, choose a quality profile and a root folder, then select **Save source settings**.
6. If your media server has a library for it, add the server under **Open in** in the tab **Services**, select **Choose libraries** and assign that library to **Private**. Never assign it to another category: the members of that category would see it.

**You see** "Statement by" with your name and the time, and "Discover ready". No member has access yet.

With the operator statement you confirm that

- adult content is legal where you operate this server,
- you enable it only for adults who want it,
- you are responsible for the content and the sources you connect.

## Allow a member

1. Open the member under **People → Members**. Under **Entitlements**, turn on **Private**.
2. Confirm that this person is an adult and wants to see the category, with **Switch on for this member**.
3. Choose **Approval** or **Auto**, then select **Save entitlements**.

The member then opens the area from the menu under their name, with **Show Private**. It closes after 30 minutes without activity and when they sign out.

A **quota** works as in [the other categories](/members/#set-a-quota): in the tab **Quota**, or for one member on their page. The tab **Follows** limits how many requests Starr makes by itself per follow and week.

## Who sees what

- **Other members** find no menu entry, no search result and no hint. Its addresses answer them like pages that don't exist.
- **Admins** see requests as "Private category", without title or member, until they select **Show to decide** and confirm. Every admin can do that.
- **Notifications, Starr's log and the audit log** never name a title. Emails, Discord and webhooks do say that something is about a private category.

Three things are outside of that:

- **Your media server.** Its own permissions decide who sees a library there. Starr hides it from other members' accounts only once the library is assigned to **Private** and [account writes are live](/accounts/#go-live), and only in accounts it manages. Until then, check the permissions on the server.
- **The member's browser.** Its history keeps the addresses they opened, also those of searches.
- **Your reverse proxy.** See the next section.

## Keep it out of your proxy's log

A reverse proxy usually logs every address it is asked for. Addresses of this category contain IDs that identify titles, and an address opened or reloaded in the browser can contain the text of a search. Starr doesn't log them, but your proxy may.

Turn off its access log for everything that starts with:

- `/private`
- `/api/v1/private`
- `/api/v1/images/stashdb`

In nginx, add a `location` for each, with the same proxy settings as your main one and `access_log off;`. In Caddy, use `log_skip` with a matcher.

That is not enough if your proxy also logs the referring page (`Referer`), as nginx does in its `combined` format: while somebody is in the area, other lines can then name its addresses. Leave that field out of the log for Starr.

## Turn it off

Turn off **Offer Private to members** and confirm.

- **At once:** the area closes for everybody. The operator statement is cleared, so turning it on again asks for it. The cached catalog data and images are deleted.
- **What waits:** open requests, until you turn it on again.
- **What stays:** requests, follows, each member's permission and the settings of the services, in case you turn it on again. Older [backups](/backups/) also still contain what was there.
- **Never touched:** what is in Whisparr and on your media servers. On servers with live account writes, members lose the libraries of this category, and an account whose member has no other category there is turned off.

To take the category from one member only, turn off **Private** on their page.
