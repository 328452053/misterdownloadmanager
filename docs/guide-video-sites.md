# Which sites can MDM download videos from, and why does one fail or stop at a lower quality?

[← Back to docs index](README.md)

MDM downloads videos from the sites **yt-dlp** can read: YouTube, Vimeo, Dailymotion, Twitch, TikTok, X, Instagram, Facebook, Reddit, SoundCloud, Bilibili and well over a thousand more. yt-dlp keeps [the full list of supported sites](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md). A site that isn't on it can still work when its page names its video plainly, or when the extension's **Media on this page** sees the stream the page plays.

Whether a video downloads, and in which qualities, depends on what the site gives: to a visitor who is signed in or not, from your network, on that day. The sections below go through the usual reasons, in order.

## The video needs you to be signed in {#signed-in}

Private, members-only, age-restricted and friends-only videos, and some whole sites (Instagram, often), give their video only to a signed-in viewer. MDM then says *This video needs you to be signed in*.

- **Use the Download video button over the video in your browser.** It passes your sign-in for that page on, from the window you're in. Nothing to set up.
- **For a pasted address** (Add URL, **Tasks → Download video from a page**, a playlist), choose your browser in **Options → Sites Logins → Cookies for video sites**: yt-dlp then reads that browser's cookies. Sign in to the site in that browser first. On Windows, choose Firefox: Chrome, Edge and Brave keep their cookies locked there, and yt-dlp can't read them. Or choose **From a file** and a `cookies.txt` (or JSON) file you exported from your browser: each site gets only its own cookies from it ([Cookies for video sites](options-sites-logins.md#cookies-for-video-sites)).

Step by step: [How do I download a video that needs me signed in?](guide-video-signed-in.md)

## The quality is lower than in the browser {#lower-quality}

MDM lists every quality yt-dlp finds for the page, with its size. When your browser plays a higher one than MDM lists:

1. **Look it up signed in.** A site may give a viewer who isn't signed in fewer or lower qualities than a signed-in one, or none; a pasted address looked up with **Cookies for video sites** off is such a viewer. Use the **Download video** button, which passes your sign-in, or set **Cookies for video sites** as above, and look it up again.
2. **YouTube: a JavaScript runtime.** Without one, YouTube's list is short: sometimes only the sound and a low quality. MDM says *YouTube needs a JavaScript runtime to list its video qualities*: click **Install Node.js**. See [A JavaScript runtime for YouTube](video.md#javascript-runtime).
3. **Update yt-dlp.** In **Download video from a page**, click **Helpers...**, then **Check for updates**. Sites change how they serve their qualities, and a newer yt-dlp follows them.
4. **The site's own limit.** A site may keep its best qualities for its own app, its paid plan or its own player. Then no program gets them, and MDM can't either.

To choose the quality, the file type or only the sound: [How do I choose a video's quality, MKV or only the sound?](guide-video-quality-format.md)

## The video fails {#fails}

Point at the download's **Status**, or open its progress window, to read the message.

| The message says | What to do |
|---|---|
| **This video needs you to be signed in** | Pass your sign-in on, as [above](#signed-in). |
| **No video this can download on that page** | Use the video's own page: open the post or the video itself, not a feed, a channel or a search. |
| *Unable to extract*, *HTTP Error 403*, *Requested format is not available* | Update yt-dlp (**Helpers... → Check for updates**). MDM does it by itself too, and tries a failed video once more with a newer yt-dlp. |
| *YouTube needs a JavaScript runtime to list its video qualities* | Click **Install Node.js**. |

More messages and what they mean: [Why can't MDM download a YouTube video?](guide-youtube-video-fails.md) and [If a video won't download](video.md#if-a-video-wont-download).

## Videos MDM can't download {#cant}

- **Protected videos (DRM):** most paid streaming services, Netflix among them, lock their videos, and MDM doesn't try. The extension's **Media on this page** shows such a stream as **Protected**.
- **A video in a feed:** over a video in a social site's feed, the button may turn amber and say **Open the post to download it** when the feed doesn't say which post the video belongs to. Open the post, then use the button there.

Downloading may be against some sites' terms. Download only videos you have the right to.

## Next steps

- [How do I download a video from Facebook? →](guide-video-facebook.md)
- [How do I download a video from Instagram? →](guide-video-instagram.md)
- [Download a video from a page →](guide-video-from-page.md)
- [All how-to guides →](how-to.md)
