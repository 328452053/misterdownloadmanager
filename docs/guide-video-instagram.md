# How do I download a video from Instagram?

[← Back to docs index](README.md)

Open the reel or the post in your browser, signed in to Instagram, and click MDM's **Download video** button over the video. Instagram often gives its videos only to a signed-in viewer, and the button passes your sign-in on. Without the extension, copy the reel's or the post's link into **Tasks → Download video from a page**, with your browser (or **From a file**, a `cookies.txt` you exported) chosen in **Options → Sites Logins → Cookies for video sites**.

## With the button over the video

1. Sign in to Instagram in your browser, with MDM's extension added ([Catch downloads from your browser](guide-catch-browser-downloads.md)).
2. Open the reel or the post, or point at the video in your feed: MDM's **Download video** button appears over it.
3. Click it and choose a quality, or **Audio** for the sound only.

If the button turns amber and says **Open the post to download it**, open the post itself (click its date, or the video) and use the button there.

## With the link

1. Copy the reel's or the post's link: `instagram.com/reel/...` or `instagram.com/p/...`.
2. In MDM, choose **Tasks → Download video from a page**, paste it into **Page address** and click **Look up**.
3. Pick a quality and click **Download Now**.

If MDM says *This video needs you to be signed in*, choose your browser in **Options → Sites Logins → Cookies for video sites** (Firefox on Windows: Chrome, Edge and Brave keep their cookies locked there) or **From a file** with a `cookies.txt` you exported, sign in to Instagram in it, and look the video up again. See [How do I download a video that needs me signed in?](guide-video-signed-in.md)

## On a phone

In MDM for Android, share the reel from Instagram's app to MDM, or open it in MDM's own browser. When Instagram gives nothing, MDM says *Instagram didn't give this video: it may want you signed in, or it is limiting requests for a while.* Sign in with MDM's browser, or look it up again later. See [MDM on Android](android.md).

## Still failing?

Instagram changes its pages often: update yt-dlp with **Download video from a page → Helpers... → Check for updates**. Instagram also limits how many videos one viewer may fetch in a short time: wait a while, then try again. See [Which sites can MDM download videos from, and why does one fail?](guide-video-sites.md#fails)

Download only videos you have the right to.

## Next steps

- [How do I download a video from Facebook? →](guide-video-facebook.md)
- [How do I download a video's subtitles? →](guide-video-subtitles.md)
- [All how-to guides →](how-to.md)
