---
name: Preview while downloading
title: Watch a video or play a song while it is still downloading
headline: Start watching. It's still downloading.
line: Open a video or a song in your player from the start, while MDM goes on downloading the rest.
lede: You don't have to wait for the end. Right-click a download that isn't finished, choose Preview, and your player opens the file from its start while MDM keeps downloading.
description: Preview a video or song in your player while Mister Download Manager is still downloading it, from the start and in order. Works for files, torrents and streamed (HLS, DASH) videos.
group: downloading
order: 55
since: 0.6
where: Right-click an unfinished download → Preview
help: download-list.md#opening-a-download
---

<!-- slot preview-while-downloading/F13: clip preview.webm/.mp4 + still preview.webp (6 s: right-click an unfinished Blender film, Preview, the player plays the start while the list shows the download still running). Alt: "A film playing in a player while the download list still shows it downloading" -->

## How to use it

1. Right-click an unfinished video or sound file in the list.
2. Choose **Preview**.
3. Your usual player opens it and plays.

MDM goes on downloading the whole time.

## What to know

- **It plays from the start, in order.** MDM downloads the file from its start, so the part you
  watch first is there first. It needs a little of the file to be here already, so give it a
  moment. If you jump far ahead, the player may wait or stop: that part isn't here yet.
- **Videos and songs only.** For other files, Preview stays greyed out: they can't be opened
  before they are complete.
- **A torrent** previews its largest video or sound file among the ones you chose, and MDM
  switches on **Download in order** for it until it finishes.
- **A streamed video** (an HLS `.m3u8` playlist or DASH, as many video sites use) plays too.
  MDM joins its pieces in order into one file as they arrive, so the start is there first and
  nothing is stored twice. If its sound comes separately, the preview has no sound until the
  download ends. A live stream being recorded or a protected stream can't be previewed, and
  Preview says so.
- To open the file under its own name, MDM makes a second name for it in a `.mdm-preview` folder
  beside it, and removes that when the preview is over.
- On Linux and macOS, Preview needs a drive that can give a file a second name (not FAT32 or
  exFAT).

Looking for a finished file's picture and details instead? The
[preview pane](/help/download-list.html#the-preview-pane) (**Alt+P**) shows them beside the list.
On a Mac, **Space** opens the selected finished file in the system's
[Quick Look](/help/download-list.html#quick-look) panel, as in Finder.
