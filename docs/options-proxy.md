# Options: Proxy / Socks

[← Back to Options](options.md)

The **Proxy / Socks** page of **Options** says which way MDM's connections leave your computer: straight, through the system's proxy, a script's, your own HTTP or SOCKS proxy, or held to one network adapter such as a VPN's. Open **Downloads → Options** and click the **Proxy / Socks** tab (on the second row of tabs).

![Options on its Proxy / Socks page: no proxy, the system's, a script or your own, the browser's proxy, the network adapter and FTP's passive mode](images/help/options-proxy.webp)
*Proxy / Socks: no proxy, the system's, or your own.*

## Connect without a proxy {#no-proxy}

**No proxy/socks** connects directly, when you choose it. Until you choose a setting, MDM uses **Use system settings**, and the page shows it selected: a setting you never changed in an earlier version shows as **Use system settings** too, and works as it always did. If you reach some sites only through a proxy program's system proxy (Clash, v2rayN and similar), and never changed this page, MDM keeps going through it.

With **No proxy/socks** chosen and **Use proxy/socks from a browser's request if there are download errors…** ticked, the direct connection always comes first. Only when a server gives no answer directly (its name isn't found, or the connection is refused, cut or not answered in time) is the download tried once more as **Use system settings** would go: through the system's automatic configuration script when it has one, else its proxy (on Windows, Windows' own settings). That server's next connections go through it for ten minutes; if the proxy doesn't answer either, the next try is direct again. The same goes for MDM's own requests (the update check, the checks of video streams, the search for a crash's known issue) and for video pages and image galleries (yt-dlp and gallery-dl, through MDM's relay on `127.0.0.1`, which tries each of their connections directly first, and goes on through an HTTP or SOCKS5 proxy; a script's `SOCKS4` or `HTTPS` proxy serves the downloads only). A site that answers directly, even with an error page, isn't tried through the proxy. With a network adapter chosen, connections never go around it.

With **No proxy/socks** chosen and that box unticked, nothing goes through a proxy: yt-dlp and gallery-dl are kept off Windows' proxy and the `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` variables too. A setting saved by a version before 0.6.0 with **No proxy/socks** and that box unticked keeps working as then: downloads go directly, and yt-dlp and gallery-dl follow the system's settings.

## Use the system's proxy {#system-proxy}

**Use system settings** uses the system's proxy: on Windows, Windows' own settings (**Settings → Network & internet → Proxy**, as browsers read them); on macOS its settings; on Linux the `https_proxy`, `http_proxy` and `all_proxy` variables of your session. On Windows, the `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` variables are left out, as browsers leave them out: one left behind by a proxy that no longer runs would turn every download away. To use such a proxy, choose **Manual proxy/socks configuration**.

## Use a proxy script (PAC) {#pac}

**Use automatic configuration script** takes the proxy auto-config (PAC) script your network gives: type its address (`http://…/proxy.pac`, or a file). MDM fetches it and asks it which proxy each download goes through (`PROXY`, `HTTPS`, `SOCKS`, `SOCKS5`, `SOCKS4` or `DIRECT`), as browsers do. Through a `SOCKS` or `SOCKS5` answer, the proxy looks the site's name up, as in browsers. Until the script has been fetched, or if it can't be, MDM uses the system's settings.

## Set up an HTTP or SOCKS5 proxy {#manual-proxy}

**Manual proxy/socks configuration** is your own proxy:

1. Choose **Manual proxy/socks configuration**.
2. Type the **Proxy server address** (its name or IP address, such as `127.0.0.1`) and its **Port** (such as `1080`).
3. Choose its **Type**: **HTTP** (the usual web proxy), **HTTPS** (a web proxy reached over an encrypted connection), **SOCKS5** or **SOCKS4**.
4. If it needs a login, type its **UserName** and **Password** (HTTP, HTTPS and SOCKS5; SOCKS4 has no login, so they are greyed).
5. Click **Test** (below), then **OK**.

- For an HTTP or HTTPS proxy, tick the protocols it is for (**http**, **https**). FTP downloads never go through an HTTP proxy: its **ftp** box stays greyed and says so.
- A SOCKS proxy carries every connection: web downloads, FTP, video pages and galleries (yt-dlp and gallery-dl), MDM's own downloads and the update check, and torrents if you ask (below). It has no protocol boxes; instead, **Look up site names through the proxy** (on by default) has the proxy turn the sites' names into addresses, so your own DNS never sees which sites you visit (`socks5h`, `socks4a`). Untick it only for a proxy that can't look names up; MDM then looks them up with the DNS chosen on the [Connection](options-connection.md#dns) page and hands the proxy the address.
- FTP through a SOCKS proxy always uses passive mode (the proxy can't pass the server's connections back), so **Use FTP in PASV mode** shows ticked and greyed. `ftps://` addresses (TLS from the first byte) can't go through a SOCKS proxy yet; `ftpes://` (TLS after connecting) can.
- Torrents use a SOCKS5 proxy only when **Use the proxy** is on in Torrent settings (see [Torrents and your security](torrent-security.md)). A SOCKS4 or HTTP proxy doesn't carry them.
- An address written the older way, `socks5://host` (or `socks5h://`, `socks4://`, `http://`), still works: Options shows it as its **Type** with the host alone.

The passwords are kept in the system's keychain, as [Sites Logins](options-sites-logins.md#where-passwords-are-kept) says.

![Options, Proxy / Socks: Manual proxy/socks configuration with its address, port, type, user name and password](images/help/proxy-manual.webp)
*Your own proxy: its address, port, type and login.*

## Copy Windows' proxy into MDM {#get-system}

**Get System** fills in the manual fields from Windows' proxy settings (on Windows): its HTTP proxy when it has one, else its SOCKS one (as **SOCKS5**: Windows doesn't say which version; choose **SOCKS4** if yours speaks only that).

## Test the proxy {#test}

**Test** makes one request through what the page says now (its proxy, with the DNS and network adapter Options have), to Cloudflare's `one.one.one.one`, which answers with the address it saw. The line beside the button says how long it took and the address the internet sees (the proxy's, when it carries your connections), such as **Answered in 120 ms. The internet sees 203.0.113.7.**, or why it failed: the proxy can't be reached, refused the login, or couldn't reach the site. Nothing else is sent.

![Options, Proxy / Socks: the Test button and the line that says what the test found](images/help/proxy-test.webp)
*Test: how long it took, and the address the internet sees.*

## Which proxy settings for a VPN, Tor or an SSH tunnel? {#which}

- A VPN app usually needs nothing here: it carries all the computer's traffic. To make sure MDM never goes around it, choose its [Network adapter](#network-adapter). Some VPN apps also offer a SOCKS5 proxy of their own (in their settings, with its own login): **SOCKS5**, its address, port and login.
- Tor (Tor Browser or the Tor service): **SOCKS5**, `127.0.0.1`, port `9150` (Tor Browser) or `9050` (the service), **Look up site names through the proxy** ticked. Tor carries no torrents well; leave **Use the proxy** off in Torrent settings.
- An SSH tunnel, `ssh -D 1080 you@server`: **SOCKS5**, `127.0.0.1`, port `1080`.
- Clash, v2rayN and similar proxy programs: their mixed port takes both, usually `127.0.0.1:7890` (**HTTP** or **SOCKS5**); v2rayN also has a SOCKS port, often `10808`. Or turn on their system proxy and choose **Use system settings**.
- A proxy your workplace or school gives: usually an **HTTP** one, or a script (**Use automatic configuration script**). Ask which.

## Use the browser's VPN extension for its downloads {#browser-proxy}

**Use proxy/socks from a browser's request…** is on by default. A download MDM takes from the browser goes through the proxy the browser used for it: the one a VPN or proxy extension set, the browser's own manual proxy, or its proxy auto-config script. Without it, the download would leave from your own address, and content limited to the VPN's country, or to its address, would fail. When the browser reported no proxy of its own, the download takes the page's setting; with **No proxy/socks** chosen, a server that gives no answer directly is tried through the system's proxy, as [No proxy/socks](#no-proxy) says.

The browser extension reads that proxy and hands it to MDM with each download, once you switch on **Send downloads through this browser's proxy or VPN extension** in the extension's toolbar popup (Firefox asks you once; Chrome, Edge, Brave, Opera and Vivaldi ask nothing more: see [A VPN or proxy extension](browser-integration.md#a-vpn-or-proxy-extension)).

- A proxy that asks for a login the VPN extension gives itself can't be shared: no other program has that login. The download then stops and says so, rather than going without the proxy. Use the VPN's own app, or choose its adapter under **Network adapter**.
- In Firefox, MDM sees the proxy the browser's own request for the file took, including the ones a VPN extension picks for each request. In Chrome and the other Chromium browsers, it sees the browser's proxy settings: the server for the download's scheme (honouring their bypass list) or their proxy auto-config script.

## Download only through the VPN (kill switch) {#network-adapter}

**Network adapter** is **Any (the system chooses)** by default. Pick an adapter, usually your VPN's, and every connection MDM opens goes out through it, or not at all. That covers downloads, FTP, torrents, video pages and image galleries, the DNS you chose, MDM's own downloads and the update check. It works as a kill switch: when the adapter disconnects, or the VPN is switched off, nothing goes out through your normal connection. Running downloads stop with "… is not connected" and start again when the adapter is back. The line under the list shows the adapter's address, or that it isn't connected.

1. Connect your VPN.
2. Open **Options → Proxy / Socks** and choose the VPN's adapter in **Network adapter** (its name is usually the VPN's, such as WireGuard or a TAP adapter).
3. Check that the line under it says **Every connection goes through it, from** and an address, then click **OK**.

- How it holds: Windows binds the adapter's own address. Windows then sends those packets only through that adapter (its strong host model). Linux binds the device itself (Linux 5.7 or newer), and macOS binds the interface. An address of a kind the adapter doesn't have (IPv6 on an IPv4-only VPN) is refused, not sent around it.
- The system's DNS asks the names in its own way, and Windows may ask over every adapter. To keep the names inside the adapter too, choose a DNS on the [Connection](options-connection.md#dns) page: MDM then asks it through the adapter.
- Video pages and image galleries: yt-dlp, gallery-dl and the ffmpeg yt-dlp starts can't be held to an adapter themselves, so while one is chosen MDM gives them a proxy of its own on this computer (`127.0.0.1`, with a password only they get). MDM opens their connections through the adapter, as it opens its own, and looks the names up with the DNS you chose. When the adapter disconnects, their connections close and the downloads stop with the others. Video formats that can't go through a proxy (RTMP, RTSP, MMS, FTP) are refused rather than sent around it.
- Not held to the adapter yet, so they don't start while one is chosen: `ftps://` (implicit TLS; `ftp://` with TLS is fine).
- Connections to this computer itself (`localhost`) aren't bound. A proxy on this computer carries the downloads, and where it sends them is up to it.
- On macOS a VPN that reconnects may get a new interface (`utun5` instead of `utun4`): pick it again.

![Options, Proxy / Socks: Network adapter, set to Any (the system chooses)](images/help/proxy-adapter.webp)
*Choose your VPN's adapter, and nothing goes around it.*

## FTP passive mode {#ftp-passive}

**Use FTP in PASV mode** is on by default: for FTP downloads MDM opens the data connections itself (passive mode), which works through routers and firewalls. Turn it off only for a server that needs active mode (the server connects back to you). FTP goes through a SOCKS proxy (always passive then), never through an HTTP one. See [FTP and FTPS](adding-downloads.md#ftp-and-ftps).

## Next

- [Options: Sites Logins →](options-sites-logins.md)
- [All the Options pages](options.md)
