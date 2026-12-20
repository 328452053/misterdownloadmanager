# How do I download only some files of a torrent?

[← Back to docs index](README.md)

When **Add torrent** shows the torrent's files, untick the folders and files you don't want, then click **Download Now**. **Selected** shows how many files and how much data you picked. Already added? Right-click the torrent → **Torrent** → **Files...** and untick files there, or set them to **Skip**.

## Steps

1. Open the torrent: click **Add Torrent** on the toolbar to choose a `.torrent` file, or click the arrow next to it and choose **Add magnet link...**. A magnet link clicked in the browser opens the same window.
2. **Add torrent** shows the files as a folder tree. A magnet link first gets the file list from other peers, usually within seconds.
3. Untick the files and folders you don't want. **Select none** unticks them all, so you can tick only the few you want.
4. Check **Save to**, then click **Download Now**.

![Add torrent with the file tree, Select none and Selected ringed](images/help/howto-torrent-files.webp)
*Untick what you don't want; Selected adds up what is left.*

Unticked files are not made in the folder at all.

## Find files by name

The search box over the files finds them by name or by pattern: `*.srt` finds every subtitle file, `*.mkv *.mp4` finds both kinds, and `*.mkv !*sample*` finds the videos but not the samples. While a search shows only some files, **Select all** and **Select none** become **Select these** and **Leave these out**.

To leave the same files out of every torrent (a `.lnk` or `.exe` next to a video, for example), **Excluded names...** next to **Select none** keeps a list of names that start unticked.

## Put the files straight into your folder {#no-folder}

A torrent of several files gets a folder of its own inside **Save to**, the torrent's outer folder. To put its files directly into **Save to** instead, untick **Create a folder for this torrent** in **Add torrent**: the torrent's own folders are kept inside, and **Files go to** shows where they will be. MDM remembers how you left it for the next torrent of several files. Torrents added by RSS rules, the command line or the remote control always get a folder of their own, and the box is greyed out for a torrent downloaded through a debrid account.

## Change the files later

Right-click the torrent in the list → **Torrent** → **Files...** (or open its progress window's **Files** tab). Tick a file to download it, or untick it to stop. You can also right-click files there and choose a priority: **Maximum**, **High**, **Normal** or **Skip**. **Skip** is the same as unticking.

## A magnet link takes a long time

A magnet link has to find peers before it knows its files. **Add torrent** shows how many peers it found and how many answered. After 30 seconds without an answer, it says what may be in the way, such as a firewall, a VPN or a network that blocks BitTorrent. See [A magnet link takes a long time](troubleshooting.md#a-magnet-link-takes-a-long-time).

## Next steps

- [Torrents: adding, finding files, priorities →](torrents.md#add-a-torrent)
- [How do I stop MDM from seeding after a torrent finishes? →](guide-stop-seeding.md)
- [Why does Windows Firewall ask about MDM when a torrent starts? →](guide-torrent-firewall.md)
- [All how-to guides →](how-to.md)
