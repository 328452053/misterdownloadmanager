# How do I stop MDM from catching magnet links?

[← Back to docs index](README.md)

Open **Tasks → Torrent settings...** and, on its **General** tab, tick **Leave magnet links to another program**, then click **OK**. Magnet links you click in the browser, or that other programs open, then go to your other torrent program. MDM still opens `.torrent` files as before, and a magnet link you paste into **Add URL** yourself still opens in MDM.

## Steps

1. In MDM's main window, open the **Tasks** menu and choose **Torrent settings...** (the arrow next to **Add Torrent** on the toolbar opens it too).
2. On the **General** tab, tick **Leave magnet links to another program**.
3. Click **OK**.

![Torrent settings with Leave magnet links to another program ringed](images/help/howto-magnet-leave.webp)
*Tick Leave magnet links to another program, then OK.*

From then on:

- The browser add-on leaves a plain click on a `magnet:` link to the browser, which opens it in the program your system chose for magnet links.
- On Windows, MDM stops being what Windows opens magnet links with: its magnet line in **Settings → Apps → Default apps** goes away, for your Windows account. On Linux, MDM is taken out of the magnet links' apps in your `mimeapps.list`.
- On macOS, the system can't take a default app away, only give it to another: MDM stops making itself the default for magnet links, and the program you choose for them keeps them.

To let MDM take magnet links again, untick the same box.

If MDM was installed for every account on the computer (the setup run for all users), that registration needs an administrator to change. Your other program, chosen in Windows' **Default apps**, still comes first.

## How do I stop MDM from opening .torrent files too?

On the same tab, untick **Open magnet links and .torrent files with Mister Download Manager**. Then:

- Windows (or your Linux desktop) no longer opens `.torrent` files or magnet links with MDM.
- The browser add-on leaves `.torrent` downloads and magnet links to the browser, even when `TORRENT` is in **Options → File types**.
- Right-click a link → **Download with Mister Download Manager** still sends it to MDM when you want.

![Torrent settings with Open magnet links and .torrent files with Mister Download Manager ringed](images/help/howto-magnet-open.webp)
*Untick it to leave both magnet links and .torrent files to another program.*

## How do I make MDM open magnet links and .torrent files?

Tick **Open magnet links and .torrent files with Mister Download Manager** in **Tasks → Torrent settings...** (the **General** tab), and leave **Leave magnet links to another program** unticked.

On Windows another program may already be the chosen one for them. Windows lets only you change that choice, so when Windows still opens them with another program, MDM says which, and opens Windows' **Default apps** page: there, set **MAGNET** and **.torrent** to Mister Download Manager. Firefox can keep its own choice for magnet links: in Firefox's **Settings → General → Applications**, set **magnet** to Mister Download Manager or to **Always ask**.

## How do I download a .torrent file as a plain file?

Tick **Save .torrent links as a normal download** in **Tasks → Torrent settings...**. A link to a `.torrent` file, from the browser or pasted into **Add URL**, then downloads the file itself like any other download, instead of opening **Add torrent**. Magnet links are not affected by this box.

## Next steps

- [Torrent settings, every switch →](torrents.md#torrent-settings)
- [How do I stop MDM from seeding after a torrent finishes? →](guide-stop-seeding.md)
- [How do I stop MDM from catching downloads from a site? →](guide-stop-catching-downloads.md)
- [All how-to guides →](how-to.md)
