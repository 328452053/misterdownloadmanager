# MDM on Android

[← Back to docs index](README.md)

MDM runs on Android phones and tablets (Android 8.0 or later) from version 0.6.0, with the same
download engine as on a computer and an interface laid out for a finger.

## Get it

The Android files are on the [Releases](https://github.com/anefzaoui/misterdownloadmanager/releases)
page, with `android` in their names:

| File ending | For |
|---|---|
| `-android-universal.apk` | Any phone or tablet: take this one if you're not sure. |
| `-android-arm64-v8a.apk` | Most phones (2017 and newer), smaller. |
| `-android-armeabi-v7a.apk` | Older phones. |
| `-android-x86_64.apk` | Chromebooks and emulators. |

Open the file on the phone and let Android install it. The APKs are the **full edition**. A
**Google Play edition** is coming to Google Play; it never downloads from YouTube or its video
servers, and never updates its helper programs by itself (the store updates the app). Everything
else is the same. How the computer treats the two editions when you send a download:
[Control MDM from your phone](remote-control.md#editions).

## What is there

- **Home**, the dashboard: the speed of everything running with **Pause all**, four counts that
  open the downloads they count (**Downloading**, **Unfinished**, **Finished**, **Failed**), the
  free space where downloads are saved, the connection (metered or not) and when the next
  scheduled queue starts.
- **Downloads**: the list with each file's type, name, source, progress and its own Pause, Resume
  or folder button. **Add link** rises from the bottom with the address, **Paste**, the file name
  and where it goes. A long press picks several downloads. Deleting can be undone.
- **Download video** lists a video's qualities and sounds, as on the computer
  ([Video downloads](video.md)). A site that needs you signed in works from the phone's browser.
- **Torrents**: magnet links and `.torrent` files, with their files shown by folder.
- **Queues** and the **Scheduler**: a scheduled queue starts even while MDM is closed.
- **Browser**: MDM's own web browser, with tabs, private tabs and an ad and tracker blocker
  ([The browser on Android](android-browser.md)).
- **Settings**: every setting as a phone page, in the light or dark look the phone is set to, with **Export and import settings** ([Options](options.md#export-and-import-settings)).
- **Send to**: send a download to a paired computer, or receive one from it
  ([Send downloads to a phone or another computer](remote-control.md#send-downloads-to-a-phone-or-another-computer)).

Downloads can go to a folder on an SD card or a USB drive: choose it with the folder button and
allow MDM to use it when Android asks. MDM keeps that permission after a restart; a folder on such
a drive that was chosen before MDM could do this needs to be chosen again once. Not yet in such a
folder: video downloads (they need yt-dlp and ffmpeg), torrents, moving or renaming a finished
download, and **Repair**; and **Replace existing** saves a numbered copy there instead of replacing
the file.

Downloads go on in the background. The notification says how they are going ("2 downloading,
1.25 MB/sec") and has **Stop All**; each finished or failed download gets one that says what
happened. **Back** on the list sends MDM to the background, as Android's apps do. TalkBack reads
the screens.

## Links shared to MDM

In any app, **Share** a link and choose MDM: its **Add link** sheet opens with the address filled in.
MDM can also be the phone's browser (see [The browser on Android](android-browser.md)).

## Build it yourself

The app's source and how to build it are in [android/README.md](../android/README.md).
