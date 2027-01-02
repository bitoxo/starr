---
title: Members and requests
description: Invite people, decide what they may request, work through the Inbox, and suspend or delete a member.
---

Members are the people who request things in your Starr. This page goes from the invitation to the day somebody leaves. You need at least one [category](/categories/) that is ready.

## Invite somebody

1. Under **People → Invitations**, select **Create invitation**.
2. Under **Can request**, turn on the categories this person gets. **Approval** means that you decide about every request; **Auto** means that Starr approves them at once.
3. Do they already have an account on your media servers? Choose it under **Existing accounts**. They keep it, with its password. On the other servers of their categories Starr creates one, [once you are live there](/accounts/). Choosing an account asks for your admin password and a code.
4. Select **Create link** and send the link yourself. Starr sends nothing.

:::caution
On a server where account writes are live, an existing account is changed as soon as the person joins: it then sees **only** the libraries of the categories you turned on, even if it could open everything before.
:::

**You see** "Invitation ready" and the link, only this once. It creates one account and works for 7 days, unless you chose another number. **Revoke** in the list makes an unused one invalid.

**If it goes wrong:** no category is on by default. A member without one sees "The sky is still dark"; you can add categories later.

You can also set up the account yourself: **People → Members → Add member**. You then get a link with which the person sets their password. A username can't be changed later.

## Change what a member may request

Open the member under **People → Members**. Under **Entitlements**, turn categories on or off, choose **Approval** or **Auto** for each, and select **Save entitlements**. It takes effect at once.

:::caution
Taking away a category also takes away its libraries, on every media server where account writes are live. If the member has no category left on a server, Starr turns their account there off. On Navidrome it does so with a random password, and the old password of a linked account is gone for good.
:::

## Set a quota

A quota limits how much is approved automatically. Over it, a request isn't refused; it waits for you.

- **For everybody:** in the tab **Quota** of a category, or for music under **More settings → Request quota**, choose **Limited**, a number and a period, and select **Save**.
- **For one member:** on their page, under **Request quotas**, choose **Unlimited** or **Limited** instead of **Category default**, and select **Save quotas**. This wins over the category.

It counts each new movie, season, album or podcast that a member's request starts, over the last days, not per calendar week. What somebody else already requested, what is already there, and declined or withdrawn requests don't count. With **Approval**, every request waits for you anyway.

**You see** "Over quota: 6 of 5 in the last 7 days" beside such a request in the Inbox. The member reads before requesting that this one needs approval, and when the next one is free.

Members can follow series, artists and labels. New seasons and albums are then requested in their name, by the same rules. For labels there is also a limit per week, under **Settings → Music → Follows**.

## Work through the Inbox

The **Inbox** collects what needs you. What has nothing to ask isn't there, and the number in the menu is the number of entries.

- **Suggestions:** albums at which [the sorter isn't sure](/sorter/#when-an-album-needs-you), each with what is wrong and what Starr suggests. All are ticked, and one button accepts the ticked ones.
- **Only you know:** questions you answer one by one, for example when old files would go.
- **Approve:** requests that wait for approval. **Approve** sends the request to its source. **Decline** needs a reason, which the member sees, and can't be undone.
- **Stuck:** what failed. The entry says what to do; after that, select **Submit again** or **Try again** if it offers it. Account changes that wait for you stand here too.
- **Paused:** services you told Starr not to write to.
- **Setup:** what is still missing in Starr.

To decide several requests at once, use **Approve all**, or select some and use **Approve selected** or **Decline selected**. What came in while you were reading is marked **New** and isn't part of it, nor is anything private that is hidden.

Problems that Starr or your services keep trying to solve by themselves stand below as a line and don't count.

Up to 0.16 the first three are together under **Decide**, and **Stuck** is called **Fix**.

## Take back an approved request

Under **Requests → Requests**, open the request and select **Revoke** (**from 0.17.0** under **Change something**, for each member who asked). Write a reason; the member sees it and is notified.

Nothing is deleted. If nobody else wants the title, Starr turns off the monitoring it had turned on. A running download goes on. If the member requests it again, you have to approve it, even with **Auto**. The same is true after you decline a request.

## Somebody forgot their password

On the member's page, select **New password link** and send them the link. It works once, for 7 days, and makes earlier links invalid. The current password works until they use it. The new password also goes to the media servers where they sign in with their Starr password.

## Suspend a member

On the member's page, select **Suspend**.

**You see** "Member suspended." They are signed out on every device at once and can't sign in. Their requests stay. On media servers where account writes are live, Starr turns off the accounts it manages for them; on the others they go on working.

**Reactivate** turns everything on again, except on Navidrome. There Starr set a random password, so the member has to [enter their Starr password](/accounts/#what-each-server-can-do). The old password of a linked account is gone for good.

## Delete a member

1. On the member's page, select **Delete member**. The dialog lists what happens to each account.
2. Type the username and select **Delete**. If accounts are involved, Starr asks for your admin password and a code.

**You see** "Deletion pending" and the date until which you can take it back.

- **Now:** the member is signed out. Their accounts are turned off where account writes are live, on Navidrome with a random password that **Restore** can't undo.
- **After 30 days:** Starr deletes the member and the accounts **it created**. Accounts that existed before and were linked stay turned off, but are not deleted. The username stays taken. You can [change the 30 days](/configuration/) with `STARR_MEMBER_DELETE_GRACE_DAYS`; with `0` the accounts are deleted right away.
- **Until then**, **Restore** brings the member back. They are suspended at first, so select **Reactivate** too.

Somebody who never used Starr and has no account made by it is removed at once, for good. Accounts linked to them stay as they are.

## Admins are not members

Admins run Starr. They can't request anything, and never get an account on your media servers. Add another one under **People → Admins** with **Add admin** and send them the link.

:::caution
A new admin needs [two-step verification](/accounts/#what-you-need). Without it Starr pauses account writes on all servers, and members you suspend keep their accounts there. Once the admin has turned it on, [resume](/accounts/#pause-and-resume) each server yourself.
:::

To request things yourself, you need a member too:

1. Invite yourself and join, in a private window of your browser.
2. As admin, open **Settings → Security** and link this member under **Member profile**, with its password.

**You see** **Switch to member view** in the menu behind your name. **Back to admin** asks for your admin password and a code.
