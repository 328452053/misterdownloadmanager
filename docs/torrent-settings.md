# Torrent settings

[← Back to Torrents](torrents.md)

**Torrent settings** holds every setting for torrents and magnet links: sharing after a download, what the system opens magnet links and `.torrent` files with, how MDM reaches other peers, trackers, blocklists and a watched folder. Choose **Tasks → Torrent settings...**, or the arrow next to **Add Torrent** on the toolbar. Its settings are on five tabs, as in Options: **General** (magnet links, `.torrent` files and a watched folder), **Sharing**, **Connection**, **Peers** and **Trackers**; Ctrl+Tab goes to the next one. **OK** saves; **Cancel** throws the changes away. Changes to the network switches apply the next time the torrent engine starts, so when no torrent is running.

![Torrent settings: its tabs, General shown: magnet links, .torrent files and a watched folder](images/help/torrent-settings-window.webp)
*Tasks → Torrent settings...*

## Stop seeding when a torrent finishes {#keep-sharing}

**Keep sharing torrents after they finish**, on the **Sharing** tab, is on by default, with guard rails, and never without your knowing it: the first time a torrent finishes, MDM asks once, **Yes, keep sharing** or **No, don't share**, and says what sharing does and where it stops. Your answer sets this box; change it here any time. Unticked, a finished torrent stops, like any download.

Sharing sends pieces of what you downloaded to other people downloading the same torrent, the way you got them. A finished torrent being shared says **Sharing · stops at 1.00** in the list's **Status**; **Stop** stops its sharing.

![Torrent settings: Keep sharing torrents after they finish, and where sharing stops](images/help/torrent-settings-sharing.webp)
*Untick Keep sharing torrents after they finish to stop seeding.*

## Stop seeding at a ratio, after a time, or once others seed {#share-limits}

Under **Keep sharing torrents after they finish**, three limits stop a finished torrent's sharing:

- **Stop sharing at a share ratio of**: once it has sent that many times what it has (1.00: as much as you downloaded). On at 1.00 by default. On a private tracker that asks for more, raise it or turn it off.
- **Stop sharing after sharing for … minutes**: once it has been shared that long, over all its runs. Off by default.
- **Stop sharing once other seeds reach**: once that many other seeds (peers that have the whole torrent) share it too, so your copy isn't needed. Off by default, 2 when turned on. The torrent's **General** tab shows the count.

A torrent with its own limits (right-click → **Torrent** → **Share limits...**) follows those instead. A torrent stopped by a limit says so in its event log and isn't shared again when MDM starts; raise or turn off the limit to share it again. The details are in [Torrent settings](torrents.md#torrent-settings).

## Don't seed on mobile data {#metered}

**Pause sharing on metered connections (mobile data, hotspots)**, on the **Sharing** tab, is on by default. While your connection is metered, finished torrents pause their sharing (**Paused (metered)** in the list), and go on once it isn't. Windows counts a phone's hotspot, mobile broadband, and a Wi-Fi or Ethernet you set as metered in its settings; Linux goes by NetworkManager; on Android, anything but Wi-Fi or Ethernet. macOS doesn't tell MDM, so nothing counts as metered there.

## Limit torrent upload speed {#upload-limit}

Both are on the **Sharing** tab.

- **Limit uploading for all torrents to … KBytes/sec**: off by default. Caps what all your torrents together send to other peers, while they download and while they share. A torrent's own upload limit, in its progress window, applies on top of it.
- **Use at most half of my upload speed (measured automatically)**: on by default. All your torrents together upload at most half of what your connection can send, so browsing, calls and games keep the rest. MDM measures it for 30 seconds the first time a torrent shares on a network; the line under the box shows the last measure and the cap it gives. When your own limit above is lower, yours applies.

![Torrent settings: Limit uploading for all torrents to, and Use at most half of my upload speed](images/help/torrent-settings-upload.webp)
*Torrents' upload, capped by you or by half your connection.*

## Open magnet links with MDM {#open-magnets}

**Open magnet links and .torrent files with Mister Download Manager**, on the **General** tab, makes your system open magnet links (from the browser) and `.torrent` files (from Explorer, Finder or your file manager) with MDM, for your account only. It also decides whether the browser extension hands `.torrent` downloads and plain clicks on `magnet:` links to MDM: off, they stay with the browser for your own torrent program, even with `TORRENT` in [File types](options-file-types.md#file-types). Right-click → **Download with Mister Download Manager** sends them either way.

On Windows a program already chosen in **Settings → Apps → Default apps** stays first, because Windows lets only you change that choice: when Windows still opens them with another program, MDM says which and opens its own **Default apps** page, where you set **MAGNET** and **.torrent** to Mister Download Manager. Firefox can keep a choice of its own for magnet links in **Settings → General → Applications**. Every case is in [Torrent settings](torrents.md#torrent-settings).

## Stop MDM from taking magnet links {#leave-magnets}

**Leave magnet links to another program** is off by default. Tick it when you use another torrent program (qBittorrent, Transmission...) for magnet links:

1. Choose **Tasks → Torrent settings...**.
2. On the **General** tab, tick **Leave magnet links to another program**.
3. Click **OK**.

![Torrent settings: Open magnet links and .torrent files with Mister Download Manager, Save .torrent links as a normal download, and Leave magnet links to another program](images/help/torrent-settings-magnets.webp)
*Tick Leave magnet links to another program, then OK.*

From then on the browser extension leaves plain clicks on `magnet:` links to the browser, which opens them in your other program, and MDM stops being what your system opens magnet links with (on Windows its magnet registration for your account and its **MAGNET** line in **Default apps** go; on Linux it is taken out of magnet links' apps in your `mimeapps.list`). `.torrent` files stay as **Open magnet links and .torrent files with Mister Download Manager** has them. A magnet link you paste into **Add URL**, or send with right-click → **Download with Mister Download Manager**, still opens in MDM. Untick it and MDM takes magnet links again.

On macOS the system can't take a default app away, only give it to another: MDM no longer makes itself the default for magnet links, and the program you chose keeps them. An all-users install's registration needs an administrator to change; your other program, chosen in **Default apps**, still comes first.

To keep `.torrent` files away from MDM as well, untick **Open magnet links and .torrent files with Mister Download Manager** too. To stop the browser from handing MDM any download at all, see [Options: General](options-general.md#advanced-integration).

## Download .torrent links as files {#save-torrent-files}

**Save .torrent links as a normal download**, on the **General** tab, is off by default. Ticked, `http` and `https` links to `.torrent` files, from the browser or pasted in **Add URL**, download the `.torrent` file itself like any other file, following **Download File Info** and the duplicate check, instead of opening **Add torrent**. Magnet links and `.torrent` files on your computer are not affected.

## Let other peers connect to MDM {#incoming}

These are on the **Connection** tab.

- **Accept incoming connections**: on by default. Other peers can connect to MDM, over TCP and over uTP (UDP) on the same port. Off, MDM only connects out: torrents still download, sometimes more slowly.
- **Port**: empty by default: MDM picks a port the first time and keeps it, so firewall and router rules keep working; a port typed here is always the one used.
- **Map the port on the router (UPnP)**: on by default. MDM asks your router to forward its port.
- **Windows Firewall** (Windows): the line under these says whether Windows Firewall lets other peers connect to MDM. **Allow...** adds a rule for MDM's own program file only, after Windows asks for an administrator's permission once; **Remove rule** takes it away. Without the rule, torrents still download, but peers that try to reach MDM are blocked.

See [What reaches your computer](torrent-security.md#what-reaches-your-computer).

![Torrent settings, Connection tab: Accept incoming connections, its port, uTP and the firewall's line](images/help/torrent-settings-network.webp)
*How other peers reach MDM.*

## Find more peers: uTP, DHT and local peers {#finding-peers}

uTP is on the **Connection** tab, the other two on the **Peers** tab.

- **Connect over uTP too (UDP)**: on by default. Many peers take only uTP; without it, MDM can't reach them. Off while **Use the proxy** is on, as a SOCKS5 proxy doesn't carry UDP.
- **Find peers through the DHT**: on by default. Finds peers without trackers, through other peers.
- **Find peers on the local network**: on by default. It tells the computers on your network which torrents you have, and finds the ones they share.

## Torrent protocol encryption {#encryption}

**Encryption**, on the **Peers** tab, is **Prefer encrypted connections** by default: MDM encrypts the connections it makes and talks plainly to a peer that can't. **Require encrypted connections** leaves out peers that can't encrypt; **Off (plain connections only)** refuses encrypted ones. It hides what the traffic is from a provider that slows BitTorrent down; it doesn't hide who you talk to. See [Encryption](torrents.md#encryption).

## Torrents through a SOCKS5 proxy {#proxy}

**Use the proxy (Options → Proxy / Socks, SOCKS5)**, on the **Connection** tab, is off by default and greyed until a SOCKS5 proxy is set in [Options: Proxy / Socks](options-proxy.md#manual-proxy). With it, connections to peers and web trackers go through the proxy, and incoming connections, the DHT, local peers, uTP and UDP trackers are off. If the proxy is gone from Options while it is on, torrents don't start rather than go around it. To hold torrents to a VPN instead, choose its [network adapter](options-proxy.md#network-adapter).

## Stop the torrent engine when no torrent runs {#stop-engine}

**Stop the torrent engine when no torrent is running**, on the **Connection** tab, is on by default: the engine stops a minute after no torrent is running or sharing, and nothing listens for peers. MDM starts it the first time a torrent needs it; if you never use torrents, it never listens.

## Block bad peers with a blocklist {#blocklist}

**Block the addresses in this list (P2P or eMule format)**, on the **Peers** tab, takes the address of a public IP blocklist, in the P2P (PeerGuardian) or eMule `.dat` format, plain or gzipped. MDM downloads it through your proxy settings, checks it, and fetches it again every 7 days. Peers in it are refused. Changes apply when no torrent is running. **Banned peers...** lists the peers you banned in a torrent's **Peers** tab, one a line; take a line away to lift its ban. See [Blocking addresses](torrent-security.md#blocking-addresses).

![Torrent settings, Peers tab: the blocklist and Banned peers...](images/help/torrent-settings-trackers.webp)
*A blocklist, and the peers you banned.*

## Add more trackers to old torrents {#public-trackers}

**Add the trackers of this public list to public torrents**, on the **Trackers** tab, is off by default. While it is on, every public torrent also asks the trackers of a public tracker list, so it finds peers sooner, above all an old torrent whose own trackers have gone quiet. The list is [ngosang/trackerslist](https://github.com/ngosang/trackerslist)'s best trackers unless you type another address in the box. MDM fetches it once a day. A private torrent never gets them, and turning it off doesn't take away the trackers already added.

**Own trackers...**, on the same tab, opens a window for your own trackers, one address a line (`http`, `https` or `udp`), asked by every public torrent you add from then on. Addresses on your computer or local network are refused, and torrents already in your list keep their trackers (right-click → **Add trackers...** for those).

## Add torrents saved in a folder automatically {#watch-folder}

**Add the .torrent files saved in this folder**, on the **General** tab, is empty by default. Choose a folder with **...** and MDM looks in it every 5 seconds: each `.torrent` file saved there opens **Add torrent**, as if you had opened it. With **Add them without asking (every file, to the Torrents folder)** ticked, it is added and started straight away, every file, to your **Torrents** category's folder. MDM never moves, renames or deletes the files there. Handy for a browser or a script that saves `.torrent` files.

## Next

- [Torrents →](torrents.md)
- [Torrents and your security →](torrent-security.md)
