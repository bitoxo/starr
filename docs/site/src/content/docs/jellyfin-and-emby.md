---
title: Jellyfin and Emby
description: Connect Jellyfin or Emby, assign its libraries, and give your members a link that opens each title.
---

With Jellyfin or Emby connected, Starr shows members what is already there and gives them a link to open it. Starr reads at first: no account on the server changes until you [go live](/accounts/#go-live).

## What you need

- **Jellyfin** 10.11 or later, or **Emby** 4.10 or later. You can connect both, and several of each.
- **An API key** made for Starr. In Jellyfin: **Dashboard → API Keys**, under **Advanced**. In Emby: the server dashboard, also under **Advanced**.
- **The address your members open**, if they should get links.

## Connect the server

### 1. Enter address and key

1. Under **Media stack → Services**, select **Add service**, choose **Jellyfin** or **Emby** and select **Continue**.
2. Enter the **URL** at which Starr reaches the server, such as `http://192.168.1.10:8096`, and the API key.
3. Enter the **Public URL**, such as `https://watch.example.com`. This is the address members open.
4. Select **Connect and check**.

**You see** that the server is connected.

**If it goes wrong:** [Troubleshooting](/troubleshooting/#connecting-services) explains each message.

### 2. Assign the libraries

1. Select **Go to libraries**.
2. If Starr asks what the server is used for, choose its categories and select **Read libraries**.
3. Assign each library to a category, or select **Belongs to none**. With **Decide later** the library waits in the Inbox.
4. Select **Save libraries**.

**You see** that the server is set up, and that Starr has not created any accounts.

A library belongs to one category. A category can have several libraries, such as "Movies" and "Kids' movies". To change this later, use [**Choose libraries**](/categories/#choose-the-libraries) in the category.

### 3. Check it

Look at a movie you have, as a member.

**You see** **There** (before 0.17.0 **Available**), and **Open in** with the name of your server.

**If it goes wrong:**

- **No link:** the **Public URL** is missing. Add it to the service under **Media stack → Services**.
- **The title can still be requested:** see the next section.

## How Starr recognizes a title

By its IDs, not by its name (the one exception: [open albums without Lidarr](/music-without-lidarr/#files-without-musicbrainz-tags), from 0.17.0):

| | IDs Starr accepts |
| --- | --- |
| Movies | TMDB or IMDb |
| Series | TheTVDB, TMDB or IMDb |
| Albums | MusicBrainz release group |

If a title you have looks as if it were missing, open its metadata in Jellyfin or Emby. Without one of these IDs, let the server identify the title again. For albums, the ID has to be [in the files](/music/#music-you-already-have).

Starr reads the libraries every hour, and right after you change which ones belong to a category. A new title can take that long to appear.

## Accounts for your members

Starr can create accounts on the server, with one password and the right libraries. It can also take over the ones your people have. [Accounts on your servers](/accounts/) shows how to decide that and go live.
