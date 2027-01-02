---
title: Notifications and announcements
description: Email, Discord and webhooks for admins and members, what a webhook receives, and announcements to your members.
---

Everybody sees what concerns them at the bell in Starr. This page adds email for you and your members, Discord or a webhook for you, and shows how to announce something to members.

## What you need

- For email: an SMTP server, such as the one of your mail provider, with its address, port and login.
- For Discord: a webhook of the channel, under **channel settings → Integrations → Webhooks → Copy URL**.
- Your admin password, and your code if two-step verification is on. Starr asks for them because this is where messages leave your house.

## Set up email

One mail server serves members and admins.

1. Open **Settings → Notifications**. Under **Email**, enter the **SMTP server**.
2. Choose the **Encryption**. Starr fills in the usual **Port**; change it if yours differs.
3. Enter **Username** and **Password**. Leave both empty only if the server needs no login.
4. Enter the **Sender address**, one your mail provider lets you send from.
5. If you want emails as admin too, enter an **Admin address** and tick what should go there under **Admin notifications sent here**. Nothing is ticked at first.
6. Leave **Send emails** on and select **Save**.
7. Select **Send test**.

**You see** "Test message sent.", and the email arrives at the admin address, or at the sender address if there is none.

**If it goes wrong:** the card shows "Failed" with the reason. **Send test** can be selected only after you saved.

Starr doesn't email invitations or password links. You pass those on yourself.

## Add Discord or a webhook

These carry admin notifications only, never those of members.

1. Under **Webhooks**, select **Add webhook**.
2. Choose the **Format**: **Discord**, or **JSON webhook** for anything else that takes JSON.
3. Enter a name and the **Webhook URL**, and untick what you don't want.
4. Select **Add webhook**, then **Send test**.

**You see** "Test message sent.", and the message in the channel.

**If it goes wrong:** the entry shows "Failed" with the reason. **Send test** needs the entry's switch to be on. Starr tries again a few times if the other side can't be reached, and gives up at once if it refuses the message.

## What admins can get

| Notification | `event` in the webhook |
| --- | --- |
| A request waits for approval | `approval_pending` |
| A download failed | `acquisition_failed` |
| An import is blocked at the source | `import_blocked` |
| A managed account gained admin rights in a media server | `account_privileged` |
| A media server locked a managed account | `account_locked` |
| A service has not worked for five minutes (**from 0.17.0**) | `service_failing` |
| A service works again after that (**from 0.17.0**) | `service_recovered` |

A channel that already gets one of the others also gets the two new ones after the update. You can untick them.

## What a webhook receives

Starr sends a `POST` with JSON, in English:

```json
{
  "event": "approval_pending",
  "createdAt": "2026-12-27T13:35:14.259Z",
  "headline": "Needs you: approval",
  "text": "anna asked for Example Movie (2026). It waits for your approval.",
  "url": "https://starr.example.com/admin/needs-you",
  "data": {
    "category": "movies",
    "title": "Example Movie",
    "year": 2026,
    "member": "anna",
    "requestId": 38
  }
}
```

- `data` depends on the event, and fields without a value are missing. In a test, `event` is `test` and `data` is `null`.
- `url` is `null` if [`STARR_PUBLIC_URL`](/configuration/) isn't set.
- For the [private category](/private-category/), `category` is `private`, and title, year, member and reason are missing.
- Otherwise titles and members' names are in there. Send it only where those may go.
- There is no signature. Anybody who knows the URL can post to it, so treat it like a password. Starr stores it encrypted.

## What members choose

Members turn on emails for themselves, under **Profile → Notifications**: for example when a request is approved, declined or ready to watch or listen to. Everything is off until they do, except announcements (**from 0.17.0**).

They need an email address. If somebody has none, add it on their page under **People → Members**.

## Announce something

**From 0.17.0** you can tell members about planned downtime, a new category or a house rule.

1. Open **People → Announcements** and select **New announcement**.
2. Write a title and a text. It is plain text, with one optional link, and is sent in the language you write it in.
3. Under **Who gets it**, choose **Everybody**, **By category** or **Picked members**. The private category can't be chosen: an announcement to it would tell who uses it.
4. Under **On their pages until**, keep the 7 days, choose another day, or empty the field: then it stays until each member closes it.
5. Turn on **Also send by email** if you like. This needs the email server from above. Members get it unless they switched announcements off in their profile, and each email says how. Emails leave Starr, so write nothing private in them.
6. Select **Send to … members**.

**You see** the announcement in the list. Members see it on top of their pages and at the bell. On top, each member sees only the newest one that still runs.

You can't change an announcement. **Take back** removes it from every page and bell and stops emails that still wait. Emails already sent stay sent. **Send again as new** starts another one with the same text.

Members who join later don't get it. Starr keeps announcements for 180 days.
