---
title: Accounts on your servers
description: Let Starr create and manage your members' accounts on Jellyfin, Emby, Navidrome and Audiobookshelf, and stay in control of every change.
---

Starr can give every member an account on your media servers, with one password and the libraries of their categories. It changes nothing until you go live, for each server separately. This page shows how to get there, and how to stop it.

It covers Jellyfin, Emby, Navidrome and Audiobookshelf. [What Starr touches](/what-starr-touches/#accounts-only-after-you-go-live) lists what Starr never does there.

## What you need

- The server is connected with an admin key, and a [category uses it, with its libraries chosen](/categories/#choose-the-libraries).
- **Two-step verification for every active admin**, under **System → Security**. Without it Starr doesn't go live, and pauses what is live. The pause doesn't end by itself: once every admin has it, [resume](#pause-and-resume) each server.

## Decide who gets which account

**Media stack → Accounts** shows a table with a row for each member and a column for each server. Starr reads the accounts every 15 minutes, or when you select **Scan now**. Select a field to decide:

- **Link …**: this account already belongs to the member. Starr suggests accounts with the same name, but never links one by itself. **Confirm suggestions** links all suggestions for a member; check first that it is the same person. Starr asks for your admin password and a code.
- **Create a new account**: Starr makes one, named after the Starr username.
- **No account here**: Starr does nothing for them on this server.
- **Decide later**: the same, until you decide.

Once Starr has created an account, you can't change this decision here. Suspend the member, or take away their categories on that server, to turn it off.

Members who join after you connected the server get "new account" by themselves. Members from before stay "undecided".

While the server is **Plan only**, linking changes nothing there.

:::caution
On a server that is already live, Starr applies a new link by itself within minutes and doesn't ask again. The account then sees **only** the libraries of its member's categories. If the member is suspended or has no category there, it is turned off, and on Navidrome its password is lost. Select **Pause writes** in the tab of the server before you link; **Resume…** then shows the changes first.
:::

An account that belongs to nobody in Starr, such as the one for your TV, needs nothing from you. In the tab of the server you can select **Ignore**, so that Starr doesn't suggest it.

**If it goes wrong:** "name taken" means that another account has the member's name. Link it if it is theirs, or choose **No account here**.

## Go live

Every server starts as **Plan only**. Its tab under **Media stack → Accounts** shows the plan: every step Starr would take.

:::caution
Read the plan for the accounts you linked. From going live on, a linked account sees **only** the libraries of its member's categories. If it could open all libraries before, it loses the others, also those you assigned to no category. If its member is suspended or has no category on this server, it is turned off. On Navidrome its password is then lost.
:::

1. Open the tab of the server and read the plan. If something is wrong, change the member, the category or your decision; the plan follows.
2. Select **Go live…**. If you paused the server's playlists or podcasts, resume those first. The dialog counts the changes and shows the first steps.
3. Select **Go live** and confirm with your admin password and a code. Starr doesn't ask again for the next five minutes.

**You see** "… is live: Starr applies the plan now." From then on Starr keeps the server in sync by itself. If somebody turns a managed account on or off there, or changes its libraries, Starr changes it back. If that has to wait for you, the **Inbox** shows it.

**If it goes wrong:** a member stays "to be created" until Starr has their password; see the next section. If a scan is "incomplete", Starr writes nothing. On Audiobookshelf, check that the key's user can see all libraries, all tags and explicit content.

## Passwords and "My services"

Starr keeps only a hash of a password, so it can't pass on one that was entered earlier. That is why the order matters:

- **You go live first, then invite:** the account is created when the member joins.
- **The member was there first:** they open **My services** in Starr, select **Activate with your password** and enter their Starr password once. Starr notifies them.

Linked accounts keep their old password. The member can select **Use my Starr password here** when it suits them. On Jellyfin, Emby and Navidrome this signs out their devices.

After that, a new Starr password also applies on these servers. If a password can't reach a server within an hour, Starr deletes its copy and asks the member again.

## What each server can do

| Server | Turning an account off | Good to know |
| --- | --- | --- |
| Jellyfin, Emby | Yes | A new password signs out all devices. |
| Navidrome | No: Starr sets a random password | To get back in, the member enters their Starr password under **My services**. An old password of a linked account is lost. |
| Audiobookshelf | Yes | Devices that were signed in get back in when you reactivate the member, and a new password signs nobody out. New accounts don't see podcasts marked explicit until you allow it there. |

## When Starr waits for your approval

A live server doesn't get every change without asking. Starr holds the whole plan of a server back when

- **more than 5 steps within an hour** would turn off or delete accounts or take libraries away. Steps already taken in this hour count too. Turning off a category for many members does this.
- **the last complete run is more than an hour old** and changes are due, for example after Starr was stopped.

Until you decide, new accounts and passwords on this server wait too.

1. In the **Inbox**, open "… account plan waits for you" with **Review plan**.
2. Read the steps. Not what you wanted? Undo the cause, such as the category you turned off, and the plan changes with it.
3. Select **Approve…**, then **Approve and apply**.

**You see** "Plan approved: Starr applies it in … now." This holds for exactly these steps, once.

## Pause and resume

**Pause writes** in the tab of the server stops all account changes there, without a password. Do this before you work on accounts on the server itself, and before a large change in Starr that you want to look at first. Playlists of mixes and approved podcasts for this server wait too. The plan goes on being updated.

**Resume…** shows what has piled up. **Resume and apply** carries it out, after you confirm it's you.

:::caution
While a server is paused or plan only, suspending or deleting a member doesn't reach it: their account there goes on working. Turn it off on the server yourself if it can't wait.
:::

## When the server is too old

**From 0.17.0** Starr changes no account on a server older than it supports, and the buttons to go live, resume or approve are missing. After the update it goes on; if changes are still due after more than an hour, they wait for your approval. Up to 0.16.0 only Audiobookshelf is protected like this. [Services and versions](/services/#older-versions) has the details.

## When a member leaves

[Suspending](/members/#suspend-a-member) turns their accounts off, and [deleting](/members/#delete-a-member) also removes the ones Starr created, after 30 days. Linked accounts are never deleted. Administrators on the server are never changed, whatever you do in Starr.
