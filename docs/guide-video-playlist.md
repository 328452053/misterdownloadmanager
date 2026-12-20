# How do I download a whole YouTube playlist or channel?

[← Back to docs index](README.md)

Paste the playlist's address (`youtube.com/playlist?list=…`) or the channel's videos (`youtube.com/@name/videos`) into **Tasks → Download video from a page** and click **Look up**. MDM lists every video, ticked. Untick the ones you don't want, choose one **Quality** for all, and click **Download Now**. Each video becomes its own download, and the main queue runs them a few at a time.

## Steps

1. Copy the address of the playlist, or of the channel's **Videos** page.
2. In MDM, open **Tasks → Download video from a page**, paste the address into **Page address** and click **Look up**. Pasting it into **Add URL** (**Ctrl+N**) works too.
3. The window lists the videos, each with its length, as they come in. A channel comes 50 videos at a time, newest first: **Load more** lists the next 50.
4. Untick the videos you don't want, or use **Select all** and **Select none**.
5. Choose the **Quality**: **Best quality**, **Most compatible (H.264 + AAC)**, **Up to** a height (such as 1080p), or one of the **Audio only** choices for the sound alone.
6. Check **Save to**: the videos go into a folder named after the list, inside it.
7. Click **Download Now**, or **Later** to add them without starting.

![The video window listing a playlist's videos with the quality for all ringed](images/help/howto-video-playlist.webp)
*Every video ticked; one quality for all.*

**Download Now** starts the main queue, which runs as many videos at once as the Scheduler says (**Download [N] files at the same time**). Adding more than 500 at once asks first.

## Number the files in order

**File names**, under **Quality**, names each file. It starts as `{title}`; type `{number} - {title}` to get `01 - First video.mp4`, `02 - …` in the playlist's order. `{channel}`, `{date}` and `{id}` work too, and the line under the box shows the first file's name.

## Subtitles and MKV for the whole list

**Subtitles** applies to every video, as for a single one. The box after **Quality** saves every video as an MP4 or an MKV.

## A video opened from a playlist

A YouTube address that points at one video inside a playlist (`watch?v=…&list=…`, or `youtu.be/…?list=…` from **Share**) names both. Pasted into **Add URL**, MDM asks first, before looking anything up: **This video** downloads that one video, **The whole playlist** lists the playlist's videos as above. Escape or the window's close button adds nothing. A video in one of YouTube's automatic mixes (`list=RD…`) is downloaded alone without asking: YouTube doesn't show a mix as a playlist that can be listed. So is a video in your own **Watch later** or liked videos (`list=WL`, `LL`, YouTube Music's `LM`), which YouTube lists only to you, signed in. YouTube Music's own playlists (`list=RDCLAK5uy_…`) are playlists like any other and ask. In **Download video from a page**, an address typed or pasted into **Page address** is looked up as the one video.

To keep only a stretch of one video, tick **Only a part** in the video window: see [Download only a part](video.md#part).

## Next steps

- [Playlists and channels, in detail →](video.md#playlists-and-channels)
- [How do I choose a video's quality, MKV or only the sound? →](guide-video-quality-format.md)
- [How do I download one file at a time? →](guide-one-download-at-a-time.md)
- [All how-to guides →](how-to.md)
