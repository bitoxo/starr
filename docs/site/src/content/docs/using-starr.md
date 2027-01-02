---
title: Using Starr
description: For members. Join with your invitation, find and request something, see how far it is, and open it in your app.
prev: false
---

Somebody who runs a media server, your **admin**, has invited you to Starr. Here you ask for something to watch or listen to, see how far it is, and open it once it is there. What you see depends on what your admin has opened for you.

There is nothing to install: Starr opens in your browser.

## Join with your invitation

1. Open the link your admin sent you. It works once, and only until the date shown on the page.
2. Choose a username, unless your admin has picked one. You can't change it later. Enter your email address.
3. Choose a password of at least 8 characters. You may need it on your TV too, see [your one password](#your-services-and-your-one-password).
4. Select **Create account**.

**You see** the page **Discover**, and are signed in.

**If it goes wrong:** "This invitation can't be used": check that you copied the whole link, or ask your admin for a new one. "The sky is still dark" means that your admin hasn't opened anything for you yet.

## Find and request something

1. Browse **Discover**, or type a title into the search. Search finds more than Discover shows. For a song, type its title together with the artist.
2. Open the title and select **Request movie**, **Request album** or **Request podcast**. For a series, select **Choose seasons**, tick the seasons and select **Request … seasons**.

**You see** where your request stands, right there and under **Requests**.

If somebody else asked for it already, you can request it too, to see how far it is. If it is there already, you see **There** (before 0.17.0 **Available**) and a button to open it.

**If it goes wrong:** "Requests in this category aren't open yet" means that your admin hasn't finished setting it up.

## What happens to your request

Depending on your admin's settings, a request waits for approval or is approved at once. **From 0.17.0** one word says where it is, the same for movies, series, music and podcasts:

- **Requested**: your admin has to say yes.
- **Coming**: approved. New or rare titles can take a while.
- **There**: it is there, all of it or a part. Select **Open**.

A second line appears only if there is more to say: when it comes out, that nothing has been found yet, which seasons or how many tracks are still missing. "Takes a little longer" means that it is stuck somewhere. You don't have to do anything.

Under **Requests**, the menu **⋯** beside a request has the rest: **Withdraw** until it is approved, **Cancel request** as long as that is possible, and **Hide** once it is over. Declined and withdrawn requests, and what is no longer there, stand under **Closed**. If your admin declined it, you see the reason.

### Your allowance

Your admin can limit how much is approved without asking them. Your **Profile** then shows **Your allowance** and, once it is used up, when the next request is free. If you go over it, your request isn't refused: it waits for approval.

## Follow what continues

- **Series:** open it and select **Follow** under **Follow new seasons**. Starr then requests each new season for you.
- **Artists:** select **Follow** on their page. Starr requests what they release from now on, and what came out in the last 30 days.
- **Record labels:** the same for new releases only, up to a weekly limit.

These requests need approval or use up your allowance like any other. **Unfollow** stands at the bottom of **Requests**.

## Get told

The bell at the top tells you when a request is approved, declined or ready. Under **Profile → Notifications** you choose what also comes by email, if your admin has set up email.

**From 0.17.0** your admins can also send announcements, for example before a planned downtime. They can come by email too, unless you switch that off there.

## Your services and your one password

**My services** lists the servers where you watch and listen, with the address your apps need. On a phone it is a tab in your **Profile**.

- **Ready**: sign in there with your Starr username and password, unless the card shows another username.
- **Needs your password**: select **Activate with your password** and enter your Starr password once.
- **Uses your old password**: your account from before still has its old password. **Use my Starr password here** changes that.
- **Being set up**, **Waiting for your admin** or **Not decided yet**: nothing for you to do.

To change your password, open **Profile → Account**. The new one also goes to the servers named there, and some of them sign out your devices.

**Forgot it?** Starr sends no email for this. Ask your admin for a new password link.

## Open titles in your own app

**Open in …** leads to the web page of the media server. **From 0.17.0** it can lead to your app instead: select **Use another app** beside it, or choose the app under **Profile → Preferences**. Your choice applies to this device only, with one app for movies and series and one for music. **In the browser** stays beside the button; under **Requests** it is in the menu **⋯**.

| App | Runs on | Opens |
| --- | --- | --- |
| Infuse | iPhone, iPad, Mac | movies, series from Jellyfin or Emby |
| Emby | iPhone, iPad | movies, series from Emby |
| Emby | Android | movies, series from Emby |
| Moonfin, Fladder | phone, computer | movies, series from Jellyfin |
| Swiftfin | iPhone, iPad | movies, series from Jellyfin |
| Finamp | phone, computer | albums from Jellyfin |
| Tempus | Android | albums from Navidrome |

Infuse, and Emby on an iPhone, were tried on a device; the others not yet. You see only apps that fit your servers. The app must be signed in to the same server. In Infuse, add the server to the library, not in direct mode.

**If it goes wrong:** Starr can't tell whether an app is installed. If it is missing, an iPhone or a computer shows an error or does nothing; Android should open the web page. Select **In the browser** then. Other apps, such as the official Jellyfin app, can't be opened this way.

## Trailers

**Trailer** on a movie or series opens YouTube in a new tab. **From 0.17.0** your admin can let trailers play in Starr. Your browser then contacts YouTube and Google, but only once you select **Trailer**. They see your IP address and the address of your Starr. If a video doesn't play, use the link to YouTube beside **End trailer**.

## Music

If your admin has opened music for you, Starr can also make playlists from what you play: see [Your listening and mixes](/your-listening/).
