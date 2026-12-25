# How do I download a video's subtitles?

[← Back to docs index](README.md)

In MDM's video window, choose the language in the **Subtitles** list before you click **Download Now**. They are saved beside the video as an SRT file with the video's name, or inside the video when you tick **Put them into the video**. To keep only the subtitles, pick **Subtitles only**, the last line of the list of qualities.

## Subtitles with the video

1. Open the video window: paste the video's page address into **Add URL** (**Ctrl+N**), or open **Tasks → Download video from a page** and click **Look up**.
2. Pick a quality.
3. In **Subtitles**, choose a language. The uploader's own languages come first (and **All the uploader's** when there are several), then the site's automatic captions, marked *automatic*.
4. To keep them inside the file, tick **Put them into the video**. Left unticked, they are saved beside it.
5. Click **Download Now**.

![The video window with the Subtitles list and Put them into the video ringed](images/help/howto-video-subtitles.webp)
*Choose a language; tick Put them into the video to keep them inside the file.*

Saved beside the video, they get its name and the language, such as `My video.fr.srt`. Players such as VLC and MPV pick them up on their own. Inside the video, they are tracks you switch on in the player; that needs ffmpeg, and an MP4 or MKV video.

## Save only the subtitles, without the video

1. In the list of qualities, pick **Subtitles only**, after the **Audio only** lines. MDM picks a language in **Subtitles** at once (MDM's own language when the video has it, else the video's own, else the first one); change it if you want another.
2. Click **Download Now**.

Only the subtitle files are saved, named as the video would be. The video and its sound are not downloaded.

For a whole playlist, **Subtitles only** is the last line of its qualities, and **Subtitles** starts on **Each video's own language**.

On the command line:

```
misterdownloadmanager-cli video-get -f "subs:" --subs en --auto-subs -o . <address>
```

`--subs` takes the languages that `video-info` lists for the video. Leave out `--auto-subs` to get the subtitles the uploader wrote, instead of the site's automatic ones. For many videos, from a playlist or a file of addresses, see [Save only the subtitles](command-line.md#subtitles-only).

From the browser: open the menu of the download button over the video and choose **Subtitles only**. It is there once MDM has looked the video up and found subtitles, and it saves them without opening MDM's window.

## A subtitle is missing

A site may refuse subtitles when it is asked too often; YouTube does, most of all for translated captions. The video is saved all the same. MDM asks once more after 20 seconds, and if they still don't come, the **Download complete** window and the download's log say which ones are missing. Try them again later.

A sound-only line (**Audio only**, MP3, Opus, FLAC) has no subtitles.

## Next steps

- [Subtitles, in detail →](video.md#subtitles)
- [How do I choose the quality, MKV or only the sound? →](guide-video-quality-format.md)
- [Download a video from a page →](guide-video-from-page.md)
- [All how-to guides →](how-to.md)
