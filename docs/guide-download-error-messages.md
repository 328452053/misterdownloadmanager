# What does a download's error mean? (403 Forbidden, 404, link expired...)

[← Back to docs index](README.md)

When a download stops with **Error**, MDM says why in a few words. Hover over the download's **Status** in the list to read them; its progress window and **File Properties** (**Alt+Enter**) show them too. Below are the messages you are most likely to see, what each one means and what to do. What MDM fetched before the error stays on disk: once the cause is gone, select the download and click **Resume**, and it goes on from where it stopped.

For example, a download from a site that hands out links for a few hours stops the next day with **the server answered 403 Forbidden**: its link expired. Right-click it, choose **Refresh download address**, start the download again on the site, and it goes on from where it stopped.

## The server refused the file

These come back at once: MDM doesn't try the same address again, since a new try would get the same answer.

- **the server answered 403 Forbidden**: the server won't give this file to this address any more. Most often the link has expired (many sites give links that work for a few hours, or only while you are signed in). Get a fresh link with **Refresh download address**, as [Resume a broken download](guide-resume-broken-download.md#when-the-link-has-expired) shows.
- **the download link has expired (refresh the download address)**: the same, said plainly. MDM says it when the address it downloads from was one it was sent on to (most download buttons send you on to another address) or a site's link known to expire, and asking the first address again gave no fresh link. Use **Refresh download address**.
- **the server answered 404 Not Found** or **the server answered 410 Gone**: there is no file at this address (any more). The file was moved or deleted, or the link was copied wrong. Open the page you got it from and start the download again there, or use **Refresh download address** to give this download the new link.
- **the server answered 401 Unauthorized**: the server wants a user name and password. Type them in [Options → Sites Logins](options-sites-logins.md#logins) for that site, or tick **Use authorization** when you add the address ([Adding downloads](adding-downloads.md)), then **Resume**.
- **the site sent a web page instead of the file (a waiting page, a captcha or a sign-in)**: the link leads to the site's own page, not the file. Open the link in your browser and finish there; when the real download starts, the browser extension hands it to MDM. See [Troubleshooting](troubleshooting.md#a-download-says-error).

## The server is busy or down for now

MDM keeps trying these by itself, and the download stays **Downloading** meanwhile:

- **the server is busy (503 Service Unavailable); try again later** (or **429 Too Many Requests**): the server turns MDM away for now, often because it lets each visitor download only a few files at once. MDM waits and tries again, and stops only once the server has stayed busy for 5 minutes with none of MDM's connections to it open. Close other downloads from the same site (in the browser too), then **Resume**.
- **the server answered 500 Internal Server Error**, **502 Bad Gateway** or **504 Gateway Timeout**: the site has a problem of its own. MDM tries again for 10 minutes before it stops; try again later.

To have MDM start a failed download again by itself, a few times, set **Retries when a download fails** in [Options → Connection](options-connection.md#retries).

## MDM can't reach the server

The message names the server, never the rest of the address:

- **cdn.example.com refused the connection**: nothing at that address takes connections now, or something on your computer or network turned MDM away.
- **cdn.example.com could not be found**: the server's name has no address: check the link for a typo, or look at **Options → Connection → DNS**.
- **cdn.example.com did not answer in time**, **the connection to cdn.example.com was reset** or **was lost while receiving data**: the network or the server dropped the connection.

When web pages open in the browser but MDM can't connect, a security program, firewall, proxy or VPN is usually in the way: see [MDM can't connect, but the browser can](troubleshooting.md#cant-connect).

## A problem on your computer

- **the folder D:\Downloads is not available (drive removed or network share offline?)**: the download's folder is on a drive or network share that isn't there. Plug the drive back in (or connect the share), then **Resume**; or move the download to another folder: right-click it → **Move/Rename (Ctrl-M)**.
- **not enough disk space: 4.20 GB needed, 1.10 GB free**, or **the disk is full**: free some space on that drive, or move the download to another drive, then **Resume**.
- **5.20 GB is too big for this FAT32 drive (files up to 4 GB)**: drives formatted as FAT32 (many USB sticks and memory cards) can't hold a file over 4 GB. Save it on another drive, or one formatted as NTFS or exFAT.
- **the path is too long for Windows** or **the file name is too long**: the folder and the name together pass what the system allows, counting the files saved beside it while it downloads. Choose a shorter name or a folder closer to the top of the drive.

## The file itself

- **the file changed on the server**: the site replaced the file since the download started, so the parts MDM has don't fit. Right-click → **Redownload** to start again from the beginning.
- **the server can't send parts of the file, so it can't be resumed**: this server sends a file only whole. See [When resuming isn't possible](guide-resume-broken-download.md#when-resuming-isnt-possible).
- **the file's SHA-256 checksum doesn't match (the data is kept; redownload it)**: the file that arrived isn't the one the checksum you gave describes. Right-click → **Redownload**.

## Next steps

- [Tutorial: resume a broken download →](guide-resume-broken-download.md)
- [How do I make MDM retry failed downloads by itself? →](guide-retry-failed-downloads.md)
- [Troubleshooting →](troubleshooting.md)
- [Back to the docs index →](README.md)
