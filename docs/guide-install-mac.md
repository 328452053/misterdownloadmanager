# How do I install MDM on a Mac and start it the first time?

Download the `.dmg` for your Mac, drag **Mister Download Manager** to **Applications**, then let macOS open it once: the app isn't notarized by Apple yet, so macOS asks before its first start. After that it starts like any other app. MDM runs on macOS 11 or later. The pictures are from macOS 15 Sequoia.

## Take the right file {#file}

Open **Apple menu → About This Mac**:

- It shows a **Chip** (Apple M1 or later): take `MisterDownloadManager-<version>-macos-arm64.dmg`.
- It shows a **Processor** (Intel): take `MisterDownloadManager-<version>-macos-x86_64.dmg`.

Both are on [the download page](https://misterdownloadmanager.com/download.html#macos) and on [GitHub Releases](https://github.com/anefzaoui/misterdownloadmanager/releases/latest). To check that your file is ours, compare its checksum (`shasum -a 256` and the file's name, in Terminal) with the release's `SHA256SUMS.txt`: see [Is Mister Download Manager safe?](https://misterdownloadmanager.com/safety.html#check)

## Install it {#install}

1. Open the downloaded `.dmg`. A window shows **Mister Download Manager** beside your **Applications** folder.
2. Drag **Mister Download Manager** onto **Applications**.
3. Eject the disk (the **Mister Download Manager** disk on your desktop or in Finder's sidebar). The `.dmg` file can go to the Trash.

![The .dmg's window in Finder: the Mister Download Manager app beside a shortcut to the Applications folder](images/mac/mac-dmg.webp)

## Open it the first time {#first-start}

Open **Mister Download Manager** from **Applications** or Launchpad. Because the app isn't notarized by Apple yet, macOS stops it the first time.

**On macOS 15 Sequoia and later:**

1. macOS says **"Mister Download Manager" Not Opened**. Click **Done** (not **Move to Trash**).

   ![macOS's message: "Mister Download Manager" Not Opened. Apple could not verify "Mister Download Manager" is free of malware that may harm your Mac or compromise your privacy. Buttons: Done and Move to Trash](images/mac/mac-not-opened.webp)

2. Open **Apple menu → System Settings → Privacy & Security** and scroll down to **Security**. It says **"Mister Download Manager" was blocked to protect your Mac**. Click **Open Anyway**. Apple keeps that button there for about an hour after you tried to open the app; if it's gone, open the app again first.

   ![Privacy & Security in System Settings, scrolled to Security: "Mister Download Manager" was blocked to protect your Mac, with the Open Anyway button](images/mac/mac-open-anyway.webp)

3. macOS asks once more: click **Open Anyway**, then enter your Mac's login password and click **OK**, as [Apple's own steps](https://support.apple.com/guide/mac-help/open-a-mac-app-from-an-unknown-developer-mh40616/mac) say.

   ![macOS asks: Open "Mister Download Manager"? Buttons: Move to Trash, Open Anyway and Done](images/mac/mac-open-anyway-confirm.webp)

**On macOS 11 to 14:** in **Applications**, right-click (or Control-click) **Mister Download Manager**, choose **Open**, then **Open** again in the message.

macOS asks only the first time you open this copy.

## The welcome window {#welcome}

At its first start MDM opens **Welcome to Mister Download Manager**, in three steps:

1. **Language**: choose the language of every window. **View → Language** changes it later.
2. **Video helpers**: yt-dlp, ffmpeg and Node.js, which MDM needs to download videos from YouTube and over a thousand other sites. Click **Yes, download them (recommended)**, or get them later from **Tasks → Download video from a page**.
3. **Browser extension**: how to add MDM's extension to your browsers. For Safari, click **How to Add**; MDM carries Safari's extension, there is nothing to download. For Chrome, Edge, Brave, Firefox and the others, see [Browser integration](browser-integration.md).

Click **Finish**. MDM's main window opens, and its icon is in the menu bar.

![MDM's welcome window on a Mac, at its first step: Choose a language, with the list of languages and English chosen](images/mac/mac-welcome.webp)

## Where things are {#where}

- MDM keeps running in the menu bar when you close its window: click the menu bar icon to bring it back, or press **Cmd+Q** to quit. See [Getting started](getting-started.md).
- Your download list and settings are in `~/Library/Application Support/misterdownloadmanager`. Downloaded files go to your **Downloads** folder, sorted into a folder per category.
- To uninstall, quit MDM and drag **Mister Download Manager** from **Applications** to the Trash. Your list and settings stay in the folder above until you delete it.

## Next steps

- [Your first download →](guide-first-download.md)
- [Catch downloads from your browser →](guide-catch-browser-downloads.md)
- [Is Mister Download Manager safe? →](https://misterdownloadmanager.com/safety.html)
- [All how-to guides →](how-to.md)
