---
title: Leaving Lidarr
description: Switch music from Lidarr to Starr step by step, without failed requests or forgotten artists, and with what to turn off in Lidarr so that nothing is loaded twice.
---

**From 0.17.0.** This page takes you from music with Lidarr to [music without it](/music-without-lidarr/). Take the steps in this order. Up to step 7 you can go back at any time, and Lidarr can run beside Starr. But it goes on loading what it monitors, so turn off there what Starr takes over (steps [5](#albums-you-monitor-in-lidarr-yourself) and [6](#6-take-over-the-artists)), and don't wait long with step 7.

Starr [shows how far you are](#see-how-far-you-are).

## What will be different

- **Starr searches for nothing.** Lidarr finds and loads albums by itself. Without it, you bring the files, or [a program of yours](/own-service/) does. Starr knows no program for that and recommends none.
- **An album has arrived when your music server shows it**, not when files are in a folder. Tags matter more than before.
- **New albums of an artist come only if somebody follows the artist** in Starr. They are then requested in that member's name, by their approval and quota.
- **Nobody replaces files with better ones later.** Lidarr's quality profiles don't come along.
- **Your files stay where they are.** Starr moves, renames and deletes none of them.

## 1. Check your music server

Under **Settings → Music**, open **Catalogs and music servers**. Your music server has to stand under **Open in**, with your music libraries. Without one, Starr can't tell that an album has arrived, and you can't choose Starr as the source.

While Lidarr still runs, let it [tag the files it has](/music/#6-let-lidarr-tag-the-files): use **Preview Retag** on each artist's page, because the setting alone does not reliably change files Lidarr already has. Then let your music server scan again. Lidarr doesn't write MusicBrainz IDs by default, and albums without them show as available only if they were open without Lidarr and [Starr matched them](/music-without-lidarr/#files-without-musicbrainz-tags).

## 2. Decide who brings the albums

- **You do.** You need nothing else. **Requests**, with **Filter → Music** on **All open albums at Starr**, shows what is wanted, and you put the files where your music server looks for them.
- **A program of yours does.** [Connect it](/own-service/) after step 3, under **Services**. This is experimental.

[Starr's sorter](/sorter/) can tag and sort the files in both cases. It is optional and experimental too.

## 3. Switch to Starr

On the same page, under **Who brings the albums?**, select **Use Starr** in the card **Starr**. From now on Starr takes over newly approved albums. Requests that are open at Lidarr stay there, and Lidarr goes on with them. If another member requests one of these albums, that request joins them at Lidarr, unless the album failed there. Members notice nothing.

## 4. Try it with one album

Request an album, bring its files and select **Check library** at your music server under **Services**.

**You see** the request as available, and whoever asked for it is told. If it stays open, [find out why](/music-without-lidarr/#tag-your-files) before you go on.

If you connect a program or the sorter only after this, repeat the step: **Try it with one album** in [the checklist](#see-how-far-you-are) is open again until an album has come that way.

## 5. Move the open albums

After the switch, open **Settings → Music**. Under **All steps** in the card **Leave Lidarr**, or at its top once it is their turn, select **Move … albums**. Starr first stops Lidarr from looking for them.

- **Not found yet:** Starr takes the album over.
- **Complete at Lidarr, but your music server doesn't show it**, usually because the files have no MusicBrainz tags: it moves too, and nobody loads it a second time. It then waits for your music server. Starr [matches the files](/music-without-lidarr/#files-without-musicbrainz-tags) if it can, or asks you in the **Inbox**. Otherwise tag them, or select **Mark arrived**. If the files are gone, revoke the request: a new one is brought like any other album.
- **Loading, or only partly there:** the album stays with Lidarr. Wait until it is done and move again. If Lidarr doesn't monitor an album, Starr can't tell a part from the whole: turn its monitoring on there, then move again. If it never gets done, revoke the request, or see [If you remove Lidarr earlier](#if-you-remove-lidarr-earlier).
- **Monitored in Lidarr, but not by Starr:** the album stays. Turn the monitoring off in Lidarr, then move again. Only an album that is complete there moves anyway.

If albums stay, the block says how many and why. **Requests → Downloads** shows what is still with Lidarr.

### Albums you monitor in Lidarr yourself

Lidarr also looks for albums you monitor there without a request. Once somebody requests one of them, Starr has it brought too, and it is loaded twice: Starr turns off in Lidarr only what it turned on itself. So turn off the monitoring in Lidarr for the albums Starr is to bring. **Wanted → Missing** there shows what Lidarr still looks for, but not albums that aren't out yet: you find those on the artist's page.

## 6. Take over the artists

Lidarr looks for new albums of the artists it monitors, also of those nobody in Starr follows. With Lidarr gone, those would stop coming. Artists for whom Lidarr monitors no new albums (**Monitor New Albums** is set to **No New Albums**) are not among them: nothing would stop.

In [the checklist](#see-how-far-you-are), select **Choose artists** at **Take over the artists**:

1. Select **Read from Lidarr**. Starr only reads there and changes nothing.
2. **Choose the artists that matter.** The list shows those nobody follows; **All** shows the others too, with how many members follow each.
3. Select **Follow … artists** and the member who should follow them. What comes out from that day on is requested in that member's name, nothing older. Only active members who may request music are offered.
4. Repeat this for other members. Then, with none ticked, select **Leave the rest**: you are done, and new albums of the others won't come any more. **Take back** undoes this.

**Then turn off their new albums in Lidarr.** As long as Lidarr monitors new albums of an artist somebody follows, both bring them. For these artists, set **Monitor New Albums** to **No New Albums** in Lidarr. That doesn't cover announced albums Lidarr already lists, so turn off their monitoring on the artist's page, except for those still open at Lidarr. Or take step 7 soon. Leave the artist itself monitored while Lidarr still has an open album of theirs: otherwise it no longer looks for that one either.

Artists without a MusicBrainz ID in Lidarr, and "Various Artists", can't be followed. They don't keep the step open. With several Lidarrs connected, choose one after the other at the top.

If Lidarr no longer answers and Starr has no list yet, **Do without the list** appears after a failed read. Members can also follow artists themselves, on the page of each artist.

## 7. Remove Lidarr

Remove it under **Services**. Starr first says how many requests are still open there. It should say nothing of them now.

Removing Lidarr from Starr changes nothing in Lidarr. It keeps looking for what it monitors, until you turn that off there or stop Lidarr.

## See how far you are

From step 3 on, **Settings → Music** has the card **Leave Lidarr** at the top, while a Lidarr is connected or albums still wait there. It shows the next step with its button, and how many are left. The Inbox names the next step too. **All steps** shows each one with what Starr knows about it:

- **Done**, or **Open:** you can do it now.
- **Not known:** Starr hasn't read your music server, or the artists Lidarr watches.
- **Not needed:** a service that brings albums and the sorter are optional, and without a connected Lidarr there are no artists to take over.
- **Later:** other steps come first, and it names them.

**Remove Lidarr** is **Open** once nothing fails and no artist is forgotten when you remove it.

## Go back

- **Before you removed Lidarr:** select **Use Lidarr** in the same place. Starr kept its settings. Then move the open albums in the block **Open albums**: Lidarr searches for them as for new requests. Albums that are partly there stay with Starr.
- **Afterwards:** [connect Lidarr again](/music/#2-connect-lidarr), choose it under **Who brings the albums?** and choose its profiles and folder again. Then move the albums as above.

Artists that members follow since step 6 stay followed. Starr then requests their new albums at Lidarr.

## If you remove Lidarr earlier

Requests still open there fail. The members who made them see that and usually get a message. You can repair it: while music uses Starr, **Settings → Music** offers to move them. What Lidarr had completely is not loaded again.

This is also the way out for an album that never gets done at Lidarr. Once Starr has taken it over, you can select **Change something → Mark arrived** in the request. But a program of yours that brings albums gets it like any other, so pause the program until you have marked it.
