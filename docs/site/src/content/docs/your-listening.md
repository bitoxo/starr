---
title: Your listening and mixes
description: For members. Collect what you have listened to, follow the artists you play, and get playlists made from it.
---

If you have music in Starr, the menu shows **For you**. There Starr can collect what you listen to and make playlists from it. It collects nothing until you say so.

**In Starr, only you see your history.** Your admin can't open it there. But whoever runs the server could still read it in the database or a backup.

## Bring your past plays with you

Open **For you → Your listening** and go to **Your data**.

**From your music server:** if it is Navidrome, select **Get plays** and enter the username and password you use there. Starr uses them once, then deletes them.

**From Spotify:** select **Get history**. Starr leads you through it and remembers where you were:

1. Ask Spotify for your data. Choose only **Extended streaming history**.
2. Confirm the email Spotify sends you, and wait. It usually takes a few days, sometimes up to 30.
3. Upload the ZIP just as Spotify sent it, or all the JSON files if your device has unpacked it, and select **Import**. Starr deletes the file afterwards.

**You see** how many plays were added.

**If it goes wrong:** "This is a different package" means that you got Spotify's account data, which covers only a year. Request the other package.

## Let new plays come in

Your admin has to prepare the music server for this once, so ask them first.

1. Beside **New plays**, select **Turn on**. Copy the token: Starr shows it only now. Keep it to yourself.
2. Open your music server in the browser. In your personal settings, turn on ListenBrainz and enter the token.
3. Back in Starr, select **Entered**. Then play a song to the end.

**You see** **Connected** beside **New plays**, and soon your plays under **Sent by your music server**.

**If it goes wrong:** turn on scrobbling in your music app, so that it reports what you play. Then check the token, or ask your admin. **From 0.17.0** the page tells you when nothing has come for a while.

## See what you listened to

**Your listening** shows your hours by year, what you played most and when, your artists over the years, forgotten favorites, this day in earlier years, and albums you played often that are missing here.

## Follow the artists you play

Under **Follow your artists**, select **Choose artists**, tick some or take **Top 25**, **Top 50** or **All from 5 hours**, and select **Follow**. Starr then requests their new releases for you, also those of the last 30 days. Your admin sees these requests, like any other.

To find out who is meant, Starr looks up the names in the music database MusicBrainz, without saying who asks.

## Turn on mixes

Mixes are playlists made from what you listened to, out of music that is on your server. You play them in your music app, not in Starr. They need an account on a Navidrome server; if you see no tab **Mixes**, ask your admin.

Select **Turn on mixes** there. You can turn off each kind on its own.

| Mix | What is in it | New |
| --- | --- | --- |
| **Your day** | What you like to hear at this time of day | four times a day |
| **Your mixes** | Up to five, one for each corner of your taste | every day |
| **On repeat** | What you keep playing at the moment | every Monday |
| **Around an artist** | An artist you play a lot, and others you play beside them | every Monday, another artist |
| **Already here, never heard** | Songs on your server you have never played, by artists you play and others close to them | every Monday |
| **Back then** | A month or a year of yours | every Monday |
| **Wind down**, **Party**, **Sport** | Songs that fit by their sound, first the ones you play | every Monday |

**Wind down**, **Party** and **Sport** come **from 0.17.0**, and only if your admin has turned on the sound analysis. Starr goes only by the sound, so a song can be out of place.

**You see** the covers here and the playlists in your music app. Open a mix to read why each song is in it. Other members don't see your playlists; admins of the music server can.

**If it goes wrong:** "Not enough listening yet" means that Starr needs at least 200 plays by 25 artists, of music that is on your server.

## Shape your mixes

- **Not this artist** and **That was a phase** are in the menu **…** beside each song. The first keeps an artist out of all your mixes. With the second, what you played of them so far no longer counts for the next mixes. Your history and whom you follow stay as they are. Under **For you** you can take both back.
- **Keep this edition** on the page of a mix saves its songs as a second playlist, named after the mix and the day. Starr never changes or removes it.
- **Change a playlist** in your music app, and it is yours: Starr leaves it alone and stops this mix, until you select **Make a new one**.

If you turn mixes off, Starr removes its playlists. Those you changed or kept stay.

## Take your history with you, or delete it

- **Download** saves all your plays in one JSON file, which some other programs can read, but not Starr itself.
- **Delete everything** removes your plays from Starr for good and turns off your mixes. New plays keep coming in until you turn that off too. What Spotify and your music server recorded stays there, and older backups of Starr can still contain your plays. What you told your mixes about artists stays until you take it back.
