# How do I stop MDM from seeding after a torrent finishes?

[← Back to docs index](README.md)

Open **Tasks → Torrent settings...**, untick **Keep sharing torrents after they finish** on its **Sharing** tab and click **OK**. Finished torrents then stop at once instead of sharing (seeding) with other people. To share a little and then stop, keep it ticked and set a limit, such as **Stop sharing at a share ratio of** 1.00, which is on by default.

## Steps

1. In MDM's main window, open **Tasks → Torrent settings...**.
2. On the **Sharing** tab, untick **Keep sharing torrents after they finish**.
3. Click **OK**.

![Torrent settings with Keep sharing torrents after they finish ringed](images/help/howto-seeding-off.webp)
*Untick it to stop every finished torrent from sharing.*

The first time a torrent finishes, MDM also asks you once: **Yes, keep sharing** or **No, don't share**. Your answer sets the same switch, and you can change it in **Torrent settings** any time.

To stop one torrent that is sharing now, select it in the list and click **Stop**. In the **Status** column, a finished torrent that is sharing says **Sharing · stops at** and its ratio.

## Share for a while, then stop

Keep **Keep sharing torrents after they finish** ticked and choose when sharing ends, under it:

- **Stop sharing at a share ratio of**: stops once a torrent has sent that many times what it has. 1.00 means as much as you downloaded. On at 1.00 by default.
- **Stop sharing after sharing for** a number of minutes. Off by default.
- **Stop sharing once other seeds reach** a number: stops once enough other people have the whole torrent, so your copy isn't needed. Off by default.
- **Pause sharing on metered connections (mobile data, hotspots)**: on by default.

One torrent can have limits of its own: right-click it → **Torrent** → **Share limits...**.

## Limit the upload speed

On the same **Sharing** tab:

- **Limit uploading for all torrents to** caps what all your torrents together send, while they download and while they share. Off by default.
- **Use at most half of my upload speed (measured automatically)**, on by default, keeps half of your connection's upload free for browsing, calls and games.

![Torrent settings with the upload limits ringed](images/help/howto-seeding-upload.webp)
*Limit uploading for all torrents to caps them all together.*

A torrent's own upload limit, in its progress window, applies on top of these.

## Next steps

- [Torrent settings, every switch →](torrents.md#torrent-settings)
- [How do I stop MDM from catching magnet links? →](guide-stop-magnet-links.md)
- [How do I download only some files of a torrent? →](guide-torrent-some-files.md)
- [All how-to guides →](how-to.md)
