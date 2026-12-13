# Options

[← Back to docs index](README.md)

Open **Downloads → Options**, or click **Options** on the toolbar. The window has twelve pages on two rows of tabs: **General**, **File types**, **Save to**, **Downloads**, **Connection** and **Remote** on the first, **Proxy / Socks**, **Sites Logins**, **Accounts**, **Sounds**, **Regional** and **Archives** on the second. **OK** saves your changes; closing the window or pressing **Esc** throws them away. **Help**, beside **OK**, opens this page. On a phone, most of them are in **Settings**.

Each page has a help page of its own below, with every setting on it: what it does, how it starts, when to change it, and a picture of where it is. A few boxes are greyed: they are shown where people know them from other download managers, and the help page says why each is greyed.

![The top of the Options window: its two rows of tabs, General, File types, Save to, Downloads, Connection and Remote in front, Proxy / Socks, Sites Logins, Accounts, Sounds, Regional and Archives behind](images/help/options-tabs.webp)
*Two rows of tabs: click one in the back row and its row comes to the front.*

## General

How MDM starts and closes, the clipboard, the browsers it takes downloads from, the tray icon, statistics, crash reports and the shortcut that shows its window. **[Every setting on the General page →](options-general.md)**

- [Start MDM with Windows](options-general.md#launch-on-startup)
- [Download links I copy to the clipboard](options-general.md#clipboard)
- [Manifest 2 Chrome extensions (greyed)](options-general.md#manifest-2)
- [Let the browser hand downloads to MDM](options-general.md#advanced-integration)
- [Ask before deleting downloads](options-general.md#confirm-delete)
- [Delete files without the Recycle Bin](options-general.md#delete-for-good)
- [Keep downloads from private windows](options-general.md#private-downloads)
- [Turn off download statistics](options-general.md#statistics)
- [Minimize MDM to the tray](options-general.md#minimize-to-tray)
- [Keep downloading after closing the window](options-general.md#close-to-tray)
- [What a click on the tray icon does](options-general.md#tray-panel)
- [Hide the Dock icon on a Mac](options-general.md#hide-dock-icon)
- [Send crash reports by themselves](options-general.md#crash-reports)
- [A keyboard shortcut to show or hide MDM](options-general.md#show-hide-shortcut)
- [Which browsers MDM takes downloads from](options-general.md#browsers)
- [Check that the browser reaches MDM](options-general.md#test-browser-integration)
- [Let some downloads stay in the browser](options-general.md#keys)
- [The browser's right-click menu (greyed)](options-general.md#context-menu)
- [The download button over videos](options-general.md#download-panels)

## File types

Which file types the browser hands to MDM, and the sites, addresses and small files it leaves to the browser. **[Every setting on the File types page →](options-file-types.md)**

- [Which file types MDM takes from the browser](options-file-types.md#file-types)
- [Keep a site's downloads in the browser](options-file-types.md#excluded-sites)
- [Keep some addresses in the browser](options-file-types.md#excluded-addresses)
- [Leave small files to the browser](options-file-types.md#minimum-size)

## Save to

Each category's file types and folder, one folder for everything, and how finished files are dated and marked. **[Every setting on the Save to page →](options-save-to.md)**

- [Choose the category to change](options-save-to.md#category)
- [Make your own category](options-save-to.md#new-category)
- [Only files from some sites](options-save-to.md#category-sites)
- [Get the built-in categories back](options-save-to.md#restore-categories)
- [Which file types go to a category](options-save-to.md#category-file-types)
- [Change where a category's downloads are saved](options-save-to.md#category-folder)
- [Remember the last folder I chose](options-save-to.md#change-folder-on-last)
- [Save every download in one folder](options-save-to.md#one-folder)
- [Keep the server's date on finished files](options-save-to.md#creation-date)
- [Mark downloads as coming from the internet](options-save-to.md#mark-of-the-web)
- [Temporary directory (not used)](options-save-to.md#temporary-directory)

## Downloads

Which windows a download opens, when it starts, what a duplicate link does, and the User-Agent MDM sends. **[Every setting on the Downloads page →](options-downloads.md)**

- [Hide the progress window when a download starts](options-downloads.md#progress-window)
- [Start downloads without the Download File Info window](options-downloads.md#start-download-dialog)
- [Turn off the Download complete window](options-downloads.md#download-complete-dialog)
- [No pop-ups during games and presentations](options-downloads.md#full-screen)
- [Start downloading while Download File Info is open](options-downloads.md#start-immediately)
- [Choose a queue for Download Later](options-downloads.md#queue-panel)
- [A server that changes the file's date breaks resuming](options-downloads.md#ignore-modification-time)
- [Quit MDM when everything is downloaded](options-downloads.md#exit-when-done)
- [When the same link is added twice](options-downloads.md#duplicates)
- [Virus checking (greyed)](options-downloads.md#virus-checking)
- [Change the User-Agent MDM sends](options-downloads.md#user-agent)

## Connection

Connections per download, exceptions and site rules, retries, Download limits and the DNS. **[Every setting on the Connection page →](options-connection.md)**

- [Download faster with more connections](options-connection.md#connections)
- [More than 32 connections](options-connection.md#many-connections)
- [Fewer or more connections for one server](options-connection.md#exceptions)
- [Settings for one site: User-Agent, headers, proxy](options-connection.md#site-rules)
- [Retry failed downloads by themselves](options-connection.md#retries)
- [Limit how much MDM downloads in a few hours](options-connection.md#download-limits)
- [Use another DNS, such as Cloudflare or Quad9](options-connection.md#dns)

## Proxy / Socks

No proxy, the system's, a script or your own HTTP or SOCKS proxy, the browser's VPN, and the network adapter that keeps MDM inside a VPN. **[Every setting on the Proxy / Socks page →](options-proxy.md)**

- [Connect without a proxy](options-proxy.md#no-proxy)
- [Use the system's proxy](options-proxy.md#system-proxy)
- [Use a proxy script (PAC)](options-proxy.md#pac)
- [Set up an HTTP or SOCKS5 proxy](options-proxy.md#manual-proxy)
- [Copy Windows' proxy into MDM](options-proxy.md#get-system)
- [Test the proxy](options-proxy.md#test)
- [Which proxy settings for a VPN, Tor or an SSH tunnel?](options-proxy.md#which)
- [Use the browser's VPN extension for its downloads](options-proxy.md#browser-proxy)
- [Download only through the VPN (kill switch)](options-proxy.md#network-adapter)
- [FTP passive mode](options-proxy.md#ftp-passive)

## Sites Logins

User names and passwords for sites, cookies for video sites, your yt-dlp config file and the certificates you trust. **[Every setting on the Sites Logins page →](options-sites-logins.md)**

- [Save a password for a site](options-sites-logins.md#logins)
- [Where MDM keeps the passwords](options-sites-logins.md#where-passwords-are-kept)
- [Download videos that need you signed in](options-sites-logins.md#cookies-for-video-sites)
- [Use my own yt-dlp settings](options-sites-logins.md#ytdlp-config)
- [Sites whose certificate I trust](options-sites-logins.md#certificates)

## Accounts

Debrid service accounts: Real-Debrid, AllDebrid, Premiumize, TorBox and Mega-Debrid. **[Every setting on the Accounts page →](options-accounts.md)**

- [Add a Real-Debrid, AllDebrid or other debrid account](options-accounts.md#add-account)
- [The accounts list](options-accounts.md#accounts-list)
- [Turn debrid downloads off for a while](options-accounts.md#use-accounts)
- [Send torrents and magnets to the debrid service](options-accounts.md#torrents-to-debrid)
- [Use your own account only](options-accounts.md#your-account)

## Sounds

A sound when a download finishes or fails, or a queue starts or stops. **[Every setting on the Sounds page →](options-sounds.md)**

- [Play a sound when a download finishes](options-sounds.md#download-complete-sound)

## Regional

How dates, times and speeds are written, and a dubbed video's sound language. **[Every setting on the Regional page →](options-regional.md)**

- [Change the date and time format](options-regional.md#dates-and-times)
- [Show speeds in Mbit/s](options-regional.md#speed-in-bits)
- [Download videos in another language (dubbed sound)](options-regional.md#videos-sound)

## Archives

Testing and extracting archives when they finish, 7-Zip and HatchZip, archive passwords, and Link grabber. **[Every setting on the Archives page →](options-archives.md)**

- [Extract archives automatically after download](options-archives.md#extract)
- [Delete the archive after extracting](options-archives.md#delete-after-extract)
- [Check archives for damage when they finish](options-archives.md#test-archives)
- [Extract into a folder or not](options-archives.md#extract-into)
- [7-Zip for 7z and RAR archives](options-archives.md#seven-zip)
- [Extract without needing double the space](options-archives.md#hatchzip)
- [Passwords for encrypted archives](options-archives.md#archive-passwords)
- [Link grabber: look links up when they arrive](options-archives.md#grabber-check)
- [Link grabber: hide web pages](options-archives.md#grabber-hide-pages)
- [Click'n'Load from link sites](options-archives.md#clicknload)
- [How deep Link grabber reads a folder](options-archives.md#grabber-folders)

## Remote

Control MDM from your phone, pair devices, send downloads to another MDM, and aria2 RPC. **[Every setting on the Remote page →](options-remote.md)**

- [Control MDM from my phone](options-remote.md#remote-control)
- [Which address and port it listens on](options-remote.md#listen-on)
- [Pair a phone, or remove a paired one](options-remote.md#paired-devices)
- [Send downloads to another computer or a phone](options-remote.md#send-to-devices)
- [Use MDM as an aria2 RPC server (AriaNg)](options-remote.md#aria2-rpc)
## Export and import settings

**Export / Import...**, at the bottom of the window beside **OK** (on every page but **Save to**,
whose **Restore the built-in categories** has that place), takes your settings to another
computer, or back after a fresh install:

![Export / Import settings: Export to a file, Copy as text, Import from a file and Paste text](images/help/settings-transfer.webp)
*Export / Import...: your settings to a file or the clipboard, and back.*

- **Export to a file...** saves them in a file (`mdm-settings.json`), and **Import from a file...**
  reads one.
- **Copy as text** puts the same settings on the clipboard as text, to paste in a chat, a mail or
  a note, and **Paste text** reads them back in the other MDM: no file needed to move a home setup
  to a work PC. A pasted message with words around the settings is fine.

Importing never changes anything by itself. MDM first shows every setting the import would change,
its value now and the new one, and **Cancel** makes none. The settings that run a program (7-Zip,
yt-dlp's own config file), choose where downloads go, or change where MDM connects and what may
reach it (the proxy, DNS, site rules, cookies for video sites, Remote, aria2 RPC, Click'n'Load, the
start download dialog) come first, under **Check these first**, with what each does; the others
follow under **Other settings**.

You choose what comes in: every change has a check box, and **Apply** makes only the ticked ones
(and saves them as **OK** does), saying how many (**Apply 5 of 7**); a setting you leave unticked
stays as it is. All of them start ticked, except the settings that run a program: a file from
someone else shouldn't point MDM at a program unless you tick it yourself, so they start unticked
and keep their warning. The check box on a group's heading ticks or unticks the whole group (it
shows when only some are ticked), and **Select all** and **Select none** take every change. A list
in the settings (site rules, categories, your own trackers, Click'n'Load's sites, the sounds) opens
to one check box per entry the import adds, changes or takes off, so you can take one site rule
from a file and leave the rest: the entries you don't tick stay exactly as they are. Space ticks
the selected row, and Right and Left open and close a list.

Every setting goes by its name in Options (or a plain one where Options has none), and
every value reads in words: *Manual proxy/socks configuration* rather than a number, *On* or
*Off*, a speed or a size in its unit, a folder by its path. A setting the text doesn't have stays as it is, so settings
from an older version change only what they hold. Settings from a newer version are read as far
as this one understands them, and the ones it doesn't know are kept for when MDM is updated. A
folder, a program, a sound or a font that isn't on this computer is flagged in the list (a
download folder can still be made later). A folder on another computer (`\\server\share`) is
flagged as not checked: MDM doesn't open it before **Apply**. A value this version can't read is
left as it is. Text that isn't MDM's settings, or is far larger than settings are, is refused
with the reason.

What is never included: passwords and sign-ins (Sites Logins, the proxy's and site rules'
passwords, debrid accounts, archive passwords, the aria2 secret, and request headers that sign in,
which stay in the system's keychain), a sign-in written into an address (a proxy's
`user:password@host`), addresses that carry a key of their own (a private tracker's, a DNS
service's account address, a list's address with a key in it), the download list (it has its own
export, **Tasks → Export**), and what belongs to one computer: window places and sizes, the
address and folder histories, what MDM asked once, how it draws there, its file associations and
the certificates trusted on it. A site rule keeps the password this computer already has for it.

The file is readable JSON: `{"mdm_settings": 1, "mdm_version": "…", "settings": {…}}`, one key a
setting, in the same names as the settings file.

On a phone, the same four commands are in **Settings → Export and import**. An import's review
there has a switch on each change and each list entry, a row under each heading that takes its
whole group, **Select all**, and **Apply** with its count. An export there, beside an earlier
`mdm-settings.json`, is saved as `mdm-settings (2).json` and so on.

## Elsewhere

A few settings live outside this window:

- **Downloads → Speed Limiter → Settings...**: speed limits. See [Speed Limiter](connections-and-speed.md#speed-limiter) and [Keep some speed for everything else](guide-keep-speed-for-everything-else.md).
- **Tasks → Torrent settings...**: sharing, the network switches, magnet links and `.torrent` files, and file associations. See [Torrent settings](torrents.md#torrent-settings).
- **Downloads → Scheduler**: queues, start and stop times, Download limits and what happens when they are done. See [Queues and the Scheduler](queues-and-scheduler.md).
- **View → Dark Mode support**, **Always dark**, **Theme**, **Draw with**, **Interface size**, **Font** (the interface's own font file and text size) and **Language**. See [Getting started](getting-started.md#themes), [Themes](themes.md) and [Troubleshooting](troubleshooting.md).
- **Help → Check for updates...**: **Check for updates at every start** is in that window.

## Next steps

- [Options: General →](options-general.md)
- [Connections and speed →](connections-and-speed.md)
- [Browser integration →](browser-integration.md)
- [Languages →](languages.md)
