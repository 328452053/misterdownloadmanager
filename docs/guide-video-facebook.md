# How do I download a video from Facebook?

[← Back to docs index](README.md)

Point at the video in your browser and click MDM's **Download video** button over it, then pick a quality. The button passes your Facebook sign-in on, so videos only your friends or a group can see work too. Without the extension, copy the video's link and paste it into **Tasks → Download video from a page**.

## With the button over the video

1. Open Facebook in your browser, with MDM's extension added ([Catch downloads from your browser](guide-catch-browser-downloads.md)).
2. Point at the video: MDM's **Download video** button appears over it. In your feed, the button finds the post the video belongs to by itself.
3. Click it and choose a quality, or **Audio** for the sound only.
4. MDM downloads it like any file.

If the button turns amber and says **Open the post to download it**, the feed didn't say which post the video belongs to: click the post's date, or open the video on its own page, and use the button there.

## With the video's link

1. Copy the video's own link: open the video or the post on its own page and copy the address. A reel's (`facebook.com/reel/...`), a video's (`facebook.com/watch/?v=...`) and a post's own address work; your feed's address doesn't.
2. In MDM, choose **Tasks → Download video from a page**, paste it into **Page address** and click **Look up**.
3. Pick a quality and click **Download Now**.

A video that isn't public needs your sign-in with a pasted link: choose your browser in **Options → Sites Logins → Cookies for video sites** (Firefox on Windows), or **From a file** with a `cookies.txt` you exported from your browser. See [How do I download a video that needs me signed in?](guide-video-signed-in.md)

## A lower quality than in your browser? {#lower-quality}

MDM lists the qualities Facebook gives for the video. To a viewer who isn't signed in (a pasted link with **Cookies for video sites** off), a site may give fewer or lower qualities, or none. Use the button over the video, which passes your sign-in, or set **Cookies for video sites** (your browser, or **From a file**), and look it up again. If the higher quality still isn't listed, Facebook isn't giving it to programs, and MDM can't get it. More in [The quality is lower than in the browser](guide-video-sites.md#lower-quality).

## Still failing?

Update yt-dlp: **Download video from a page → Helpers... → Check for updates**. Facebook changes its pages often, and a newer yt-dlp follows it. See [Which sites can MDM download videos from, and why does one fail?](guide-video-sites.md#fails)

Download only videos you have the right to.

## Next steps

- [How do I download a video from Instagram? →](guide-video-instagram.md)
- [How do I choose a video's quality, MKV or only the sound? →](guide-video-quality-format.md)
- [All how-to guides →](how-to.md)
