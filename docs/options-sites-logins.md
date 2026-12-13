# Options: Sites Logins

[← Back to Options](options.md)

The **Sites Logins** page of **Options** keeps the user names and passwords for sites that ask for them, the cookies videos use when a site wants you signed in, your own yt-dlp settings, and the site certificates you chose to trust. Open **Downloads → Options** and click the **Sites Logins** tab (on the second row of tabs).

![Options on its Sites Logins page: a list of sites with their user names](images/help/options-logins.webp)
*Sites Logins: a user name and password per site.*

## Save a password for a site {#logins}

The list, **User names and passwords for servers/sites**, shows each **Site/path**, its **User** and its **Password** (as stars). MDM uses a site's login for every download from it.

1. Click **New**.
2. Type the **Site/path**: the site (`files.example.com`), with a path if the login is only for part of it (`files.example.com/team/`).
3. Type the **User** and **Password**, and click **OK**.

**Edit** and **Remove** change or delete the selected row. A login typed in **Add URL** (**Use authorization**) takes priority for that one download.

For `huggingface.co`, the password is your Hugging Face access token, for gated models and datasets: MDM sends it as a token, to Hugging Face only (the user name can be anything; see [Models, datasets and releases](link-grabber.md#models-datasets-and-releases)).

![Options, Sites Logins: the logins list and its New, Edit and Remove buttons](images/help/logins-new.webp)
*New adds a site's user name and password.*

## Where MDM keeps the passwords {#where-passwords-are-kept}

The passwords (these, the proxy's, the site rules' and the debrid accounts') are kept in the system's keychain: Windows Credential Manager, the keyring on Linux (Secret Service: GNOME Keyring, KeePassXC and others) or the macOS keychain; MDM's settings keep only a reference. A locked keyring is never unlocked for MDM: without one, they stay in MDM's settings, sealed for your Windows account on Windows, or readable only by you elsewhere. A line on this page says where they are now. A [portable copy](portable.md) keeps them in its own settings. They are never in an [exported settings file](options.md#export-and-import-settings).

## Download videos that need you signed in {#cookies-for-video-sites}

**Cookies for video sites** is for videos that play only when you're signed in (YouTube's "Sign in to confirm you're not a bot", a members-only video):

- **Off** (the default): yt-dlp gets cookies only from the browser's extension, when you use the button over a video.
- **From browser**: yt-dlp reads the chosen browser's cookies on this computer (Firefox, Chrome, Edge, Brave, Opera, Vivaldi, Chromium, Whale; Safari on macOS) for every video it looks up or downloads, pasted addresses included. When the extension passed the page's own cookies, those are used instead. **Profile (optional)**: a profile's name or its folder (**...** chooses one); empty, the one used last. For a browser built on Chromium that isn't listed (Helium, Thorium...), choose Chromium and its profile's folder. Chrome, Edge and Brave lock their cookies on Windows: Firefox works.
- **From a file**: yt-dlp gets the cookies of a file you exported from your browser (`cookies.txt` in the Netscape format, or a JSON export; **...** chooses it), for the same videos as **From browser**. Each video's site gets only that site's cookies from it. MDM only reads the file, again for each look-up, and never changes or uploads it; cookies never leave your computer.

A video from a browser's private window never reads them, a kept one after a restart included: it has only the cookies its private window gave. See [Sites that want you signed in](video.md#sites-that-want-you-signed-in) and [A cookie file](video.md#a-cookie-file).

![Options, Sites Logins: Cookies for video sites, Off, From browser with a browser and its profile, or From a file](images/help/logins-cookies.webp)
*Cookies for video sites: from your browser, or from a file you exported.*

## Use my own yt-dlp settings {#ytdlp-config}

**Use my yt-dlp config file** is off by default. Ticked, yt-dlp also reads its own config files (`%APPDATA%\yt-dlp\config.txt` on Windows, `~/.config/yt-dlp/config` on Linux and macOS, and the others it looks for, such as `yt-dlp.conf` in your home folder) for the videos, playlists and look-ups MDM starts, so your subtitle, thumbnail, metadata or SponsorBlock choices apply there too.

Most of what MDM chooses still wins: the folder and file name, the quality, the proxy and network adapter set in Options. MDM also keeps yt-dlp's own downloader for HTTP, FTP and HLS (one the file names, aria2c, reports no progress), leaves out a download archive, forced overwrites and marking videos as watched (which would mark every video only looked up), keeps part files (with `--no-part` the engine's streams would be downloaded again into a doubled file), and keeps the usual fix-ups. Options there that skip or filter videos (`--match-filters`, `--max-filesize`, a strict `-f`) apply too, and can make a video say it can't be downloaded. A proxy with a user name set in Options gives way to a `--proxy` in the file.

## Sites whose certificate I trust {#certificates}

**Certificates...** opens **Allowed certificates**: the sites whose security certificate you chose to trust, each pinned to that certificate's SHA-256 fingerprint. The list shows the **Site**, the **Reason** it isn't trusted otherwise (**Expired**, **Not yet valid**, **Not trusted**, **Wrong name**) and the **Certificate (SHA-256)**. **Remove** takes the selected one off; that site's next download warns again.

A site gets here when its certificate fails MDM's checks and you answer **Always for this site** in the **Security Alert** window (**Continue once** trusts it for that one download, **Cancel** stops). Only that exact certificate is trusted: when the site changes it, MDM warns again. Trust a certificate only for a server you know, such as your own NAS; [Troubleshooting](troubleshooting.md) says why a site's certificate can fail.

![Allowed certificates: the sites whose certificate you chose to trust, with the reason and the certificate's fingerprint](images/help/logins-certs.webp)
*Allowed certificates: Remove makes the site warn again.*

## Next

- [Options: Accounts →](options-accounts.md)
- [All the Options pages](options.md)
