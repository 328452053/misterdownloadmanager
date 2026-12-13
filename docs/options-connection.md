# Options: Connection

[← Back to Options](options.md)

The **Connection** page of **Options** sets how many connections each download opens, the exceptions and rules for some sites, retries, a download limit over hours, and which DNS turns site names into addresses. Open **Downloads → Options** and click the **Connection** tab. The proxy and the network adapter are on the next page, [Proxy / Socks](options-proxy.md).

![Options on its Connection page: connections per download, per-server exceptions, Site rules, retries, Download limits and the DNS](images/help/options-connection.webp)
*Connection: how many connections, through which network adapter.*

## Download faster with more connections {#connections}

**Default max. conn. number** is how many connections each download may open at once, from 1 to 32; 8 by default. Type the number or use the arrows. MDM splits a file into parts and downloads them side by side, which is faster when one connection is slowed by the server or the way to it ([Connections and speed](connections-and-speed.md) shows how).

More isn't always faster: many servers allow only a few connections from one address, and MDM notices when one refuses more and asks it for fewer (see [Exceptions](#exceptions)). Lower it on a slow or shared line, or when a site counts connections against you.

![Options, Connection: Default max. conn. number and Allow more than 32 connections](images/help/connection-number.webp)
*The number of connections each download may open.*

## More than 32 connections {#many-connections}

**Allow more than 32 connections** raises the most to 128, for the number above and for the exceptions. Off by default. Few servers allow that many from one address; it helps with your own server or a fast mirror network. Turned off again, any higher number comes back to 32.

## Fewer or more connections for one server {#exceptions}

**Exceptions** gives some servers a number of their own. The list shows each **Server** and its **Number**.

1. Click **New**.
2. Type the server's name (`downloads.example.com`) and its number of connections.
3. Click **OK**.

**Edit** and **Delete** change or remove the selected row. Rows marked **(auto)** are limits MDM learned by itself from servers that refused more connections; they can't be edited and fade away by themselves. An exception is also a site rule's number: it shows in [Site rules](#site-rules) too.

![Options, Connection: the exceptions list, a server and its number of connections, with New, Edit and Delete](images/help/connection-exceptions.webp)
*New gives a server its own number of connections.*

## Settings for one site: User-Agent, headers, proxy {#site-rules}

**Site rules...** opens **Site rules**: for every download from a site, a **User-Agent**, request headers, a number of connections, **Always connect the way a browser does** and a proxy (as in Options, none, or one of its own with its login). The list shows each rule's **Site**, **Connections**, **User-Agent**, **Headers**, **Browser** and **Proxy**; **New**, **Edit**, **Delete**, **Move up** and **Move down** change it.

Each setting comes from the first rule in the list that names the site and sets it, so put a narrower rule (`dl.example.com`) above a wider one (`*.example.com`). Use it when one site wants a particular User-Agent, an extra header, fewer connections, only browsers, or a proxy the others don't need. Every field is explained in [Site rules](connections-and-speed.md#site-rules).

![Site rules: each rule's site, connections, User-Agent, headers, browser-like connection and proxy, with New, Edit, Delete, Move up and Move down](images/help/connection-site-rules.webp)
*Site rules: settings for every download from a site.*

## Retry failed downloads by themselves {#retries}

**Retries when a download fails** is how many times a download that failed because of the network, a busy or unreachable server or a timeout starts again by itself, before it is listed as failed. 0, the default, never retries.

The tries are a short wait apart (16 seconds, then 30; a busy server's own "try again after" wins), each goes on from where the last one stopped, and the download's status counts the wait down: "Retrying in 12 s (1 of 3)". In a queue it keeps its place instead of going to the end. A missing file (404), a refused password, a full disk or a file that changed on the server is never tried again. **Stop** (or **Stop All**) during the wait stops it. Set 3 to 5 on an unsteady connection, or for downloads left running overnight.

![Options, Connection: Retries when a download fails, and its number](images/help/connection-retries.webp)
*How many times a failed download starts again by itself.*

## Limit how much MDM downloads in a few hours {#download-limits}

**Download limits** keeps MDM under a data cap: **Download no more than … MBytes every … hours** (200 MB every 5 hours until you change them). Off by default. When the limit is reached, MDM stops downloading; new downloads wait with **Waiting: the download limit is reached (Scheduler)**, and everything goes on by itself when the period is over. **Show warning before stopping downloads** (on by default) tells you when this happens and when downloads will go on. The same setting is in the Scheduler; see [Download limits](queues-and-scheduler.md#download-limits).

For a cap on speed rather than on amount, use the [Speed Limiter](connections-and-speed.md#speed-limiter).

![Options, Connection: Download limits, the megabytes every so many hours, and Show warning before stopping downloads](images/help/connection-limits.webp)
*Download no more than so many MBytes every so many hours.*

## Use another DNS, such as Cloudflare or Quad9 {#dns}

**DNS** chooses which DNS turns the servers' names into addresses for MDM's downloads, its own downloads (helpers, updates) and FTP. **The system's DNS** is the default (on Windows 11 it can already be encrypted, in Windows' own network settings). Or pick **Cloudflare**, **Google**, **Quad9**, **AdGuard** or **NextDNS**, or **Another DNS...** to type your own; **Settings...** then chooses how it is asked:

- **DNS over HTTPS** (the default) or **DNS over TLS**: encrypted, so nobody on the way sees or changes the names you look up.
- **Plain DNS**: not encrypted. MDM asks it over TCP, never UDP, so it never needs a firewall exception.
- For your own DNS: the servers' IP addresses, the name their certificate shows (TLS), or the `https://` address (HTTPS, with its IP addresses if you know them). NextDNS takes your configuration ID.
- **If it can't be reached, use the system's DNS**: off by default, so a DNS that doesn't answer stops the download with a message naming it rather than quietly showing your look-ups to the system's DNS. A name the DNS says doesn't exist never falls back (that would undo a filtering DNS).
- **Test** asks it for `github.com` and shows how long it took.

The names in your hosts file, and local names (single words, `.local`, `.lan`, `.home.arpa`, `.internal`, `localhost`), stay with the system's DNS. Video pages (yt-dlp) and image galleries (gallery-dl) use the DNS you chose only while a [network adapter](options-proxy.md#network-adapter) is chosen; otherwise, like torrent trackers, they use the system's. With a proxy, the proxy looks up the names of the sites it reaches for you.

![Options, Connection: the DNS list and its Settings button](images/help/connection-dns.webp)
*Choose a DNS; Settings... says how it is asked.*

## Next

- [Options: Proxy / Socks →](options-proxy.md)
- [All the Options pages](options.md)
