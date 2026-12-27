---
title: Plays, mixes and sound analysis
description: Let Navidrome report what members play, know what you can and can't see of it, pause playlists, and turn on the sound analysis.
---

Members with music have a page **For you**, with their listening history and playlists made from it. Each member decides whether to use it; [Your listening and mixes](/your-listening/) explains it to them. This page is about your part.

You need [music](/music/) set up with Navidrome under **Open in**. Without it, members can still import their history from Spotify, but there are no mixes and no sound analysis. The covers of mixes need Navidrome 0.61, importing past plays from it 0.64.

## Let new plays come in

Past plays need nothing from you. New ones Navidrome has to send, through its ListenBrainz support.

1. Add this to Navidrome's environment, with the address of your Starr:

   ```yaml
   - ND_LISTENBRAINZ_ENABLED=true
   - ND_LISTENBRAINZ_BASEURL=https://starr.example.com/listenbrainz/1/
   ```

2. Restart Navidrome. It must be able to reach that address.
3. Tell your members. Each one who wants it [turns on **New plays**](/your-listening/#let-new-plays-come-in) and enters their own token in their personal settings in Navidrome.

**You see** nothing yourself. On the member's page, "Connected" means that the token was used. Starr can't see Navidrome's setting.

:::caution
The address applies to the whole Navidrome. While it points at Starr, nobody's plays go to listenbrainz.org.
:::

**If it goes wrong:**

- **The member's app must report plays** to Navidrome, which most apps call scrobbling. **From 0.17.0** the member's page points to that setting when no play has come for two weeks, or none within three days of turning on **New plays**.
- **Songs without an artist tag** are not sent by Navidrome.
- **Your reverse proxy** must let `/listenbrainz/` through without a login of its own. If no member uses this, you can block that path.

## What you see, and what you don't

- **History:** Starr shows it to the member alone. An admin has no access. If you [linked a member profile of your own](/members/#admins-are-not-members), you see that one, in the member view.
- **Traces:** Starr's audit log notes that a member turned plays or mixes on or off, changed which mixes they get, or imported or deleted plays, but no song and no artist. **System → Runs** shows only counts.
- **Requests:** if a member follows the artists they play, you see the requests that come from it.
- **The database:** plays stand unencrypted in `starr.db`. Whoever can read that file or a [backup](/backups/) can read them, and the page tells members so. A backup keeps them after a member deletes them.
- **Playlists:** mixes are private in the member's account. Other members don't see them, Navidrome's admins do.

When a member lets Starr find the artists they play, MusicBrainz gets the names of these artists, not who asks. This happens only once the member opens the list; where a name fits several artists, the member picks one. **Open album** under **Missing here** searches your music catalogs for that album, also only when the member selects it. [Security](https://github.com/bitoxo/starr/blob/main/SECURITY.md#what-starr-stores) lists what is stored and when it is deleted.

## Mixes on Navidrome

Nobody gets mixes without turning them on. For that, the member needs an account on Navidrome that is [linked or created by Starr](/accounts/#decide-who-gets-which-account). Starr writes the playlists with the Navidrome login it already has.

:::note
Playlists don't wait for you to [go live](/accounts/#go-live). They are written even while Navidrome is **Plan only**.
:::

Starr changes only playlists it made itself, and leaves one alone for good once the member has changed it. **Your mixes** group artists the member plays in the same sessions, and artists who share genres where your files are tagged. **Around an artist** takes about every fifth track from that artist, and each artist's turn comes again only after the others'. In **Wind down**, **Party** and **Sport**, at most half of the songs are new to the member.

### Pause the playlists

**From 0.17.0**, open **Media stack → Categories → Music**, tab **Mixes**. Before that, the switch is under **Media stack → Services**. It appears once a member has mixes on that Navidrome.

Select **Pause playlists**; up to 0.16.0, turn off the switch beside **Playlists of mixes**.

**You see** "Paused", and an entry under **Paused** in the Inbox. Until you resume, no playlist is written or deleted.

Once account writes have been live on that Navidrome, there is no switch of its own: [pausing the account writes](/accounts/#pause-and-resume) holds the playlists too.

## Sound analysis

Starr can measure how the tracks of your library sound: tempo, loudness, key, figures on the sound, and how a small neural network hears it. **From 0.17.0** it uses this in two ways:

- In every mix, similar tracks follow each other more often.
- Members get **Wind down**, **Party** and **Sport**.

It is off until you turn it on.

1. Open **Media stack → Categories → Music**, tab **Mixes** (**from 0.17.0**; before that **Media stack → Services**).
2. Turn on **Sound analysis**.
3. It works from 1 to 6 at night, in the time zone of your browser. For other hours select **Change**; up to 0.16.0 the fields stand on the page.

**You see** how many tracks are measured and, **from 0.17.0**, about how many more nights it takes. A large library can take several nights. Tracks you add or change follow by themselves.

What it does to your server:

- **Everything stays there.** Starr reads each track from Navidrome, normally once and one after the other, and measures it itself, at low priority. The network ([MusiCNN](https://github.com/bitoxo/starr/blob/main/crates/starr-audio/model/README.md)) comes with Starr, so nothing is downloaded.
- **Your files stay as they are.** Starr keeps only figures, from which nobody can play the music again. They stay when you turn the analysis off.

**From 0.17.0** a mix uses it from its next renewal on, as far as its tracks are measured. **Wind down**, **Party** and **Sport** come once half of the songs are measured, or 1,000 in a larger library.

**If it goes wrong:**

- **The switch can't be turned on:** no Navidrome is connected, or none stands under **Open in** for music.
- **"Stuck":** the page says why, for example that Navidrome refuses Starr's login or that the disk of Starr is full. Starr tries again every 15 minutes.
- **Tracks are left out:** The page says why, **from 0.17.0** under **Details**. Some files can't be measured, and very long ones don't fit into the hours you set.
