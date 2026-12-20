# How do I let the browser extension work on every site and in private windows?

[← Back to docs index](README.md)

The MDM extension hands a download over only on a site the browser lets it read, and only in the windows it may run in. Give it **access to all websites** and, if you want, allow it in **private windows**: in Firefox on `about:addons`, in Chrome, Edge and Brave on the browser's extensions page. A browser installed as a Snap or a Flatpak on Linux may not reach MDM at all: see [the last section](#snap-flatpak).

## How you can tell

Without access to a site, the extension leaves that site's downloads to the browser, so nothing is lost, and its toolbar button's popup says why:

- At its top: *This browser doesn't let Mister Download Manager read web sites yet, so their downloads stay with the browser.* Click **Allow on all sites** under it: the browser asks you once, and you choose **Allow**.
- After a download it left: *Left to the browser:* and the file's name, then *The extension isn't allowed to read this site (the browser's site access).*

Without access, the extension can't pass your sign-in for that site on, which is why it leaves the download to the browser instead of handing over one that would fail.

## Firefox: access to all websites {#firefox-all-sites}

1. Type `about:addons` in the address bar and press Enter (or open Firefox's menu and choose **Add-ons and themes**).
2. Click **Mister Download Manager** in the list of extensions.
3. Open the **Permissions and data** tab.
4. Under **Optional**, turn on **Access your data for all websites**.

![Firefox's add-ons page, Mister Download Manager's Permissions and data tab: Access your data for all websites turned on](images/browsers/firefox-permissions.webp)
*Access your data for all websites: on.*

The other two switches aren't needed: Firefox asks for **Control browser proxy settings** only when you turn on **Send downloads through this browser's proxy or VPN extension** in the extension's popup.

Firefox 127 and later give the add-on this access when it is installed; older Firefox (ESR 115, on Windows 7 and 8.1) asks you for it afterwards, through the popup's **Allow on all sites**. Zen and LibreWolf have the same `about:addons` page.

## Firefox: private windows {#firefox-private}

Firefox runs an add-on in private windows only when you allow it, so by default downloads from a private window stay with Firefox.

1. On `about:addons`, click **Mister Download Manager**.
2. On the **Details** tab, set **Run in Private Windows** to **Allow**.

![Firefox's add-ons page, Mister Download Manager's Details tab: Run in Private Windows, Allow or Don't Allow](images/browsers/firefox-private.webp)
*Run in Private Windows: choose Allow.*

**Run on sites with restrictions** can stay at **Don't Allow**: it is about the few sites Mozilla restricts.

What MDM does with a private window's download: its cookies are never saved, and it is kept apart from normal windows' downloads. It stays in MDM's list like any other while **Options → General → Keep private-window downloads in the list** is on (as it is at first); untick it and they are gone when MDM closes. See [Keep downloads from private windows](options-general.md#private-downloads).

## Chrome, Edge and Brave: site access and private windows {#chromium}

1. Open the extensions page: `chrome://extensions` in Chrome, `edge://extensions` in Edge, `brave://extensions` in Brave (Opera and Vivaldi have their own, from their menu).
2. Find **Mister Download Manager** and click **Details**.
3. Under **Site access**, choose **On all sites** (the other choices are **On click** and **On specific sites**, which keep it from the other sites' downloads).
4. For private windows, turn on **Allow in Incognito** (in Edge, **Allow in InPrivate**).

![Chrome's extensions page, Mister Download Manager's details: Site access set to On all sites, and Allow in Incognito](images/browsers/chrome-site-access.webp)
*Site access: On all sites. Allow in Incognito: on if you want private windows too.*

The warning under **Allow in Incognito** is the browser's own, shown for every extension. A private window's downloads are handled in MDM as in Firefox (above).

## Linux: browsers installed as a Snap or a Flatpak {#snap-flatpak}

A browser installed as a Snap or a Flatpak runs in a sandbox, which decides whether it can start MDM's helper:

- **Firefox as a Snap** (Ubuntu's own Firefox) works: the first time the extension calls MDM, your desktop asks **Allow Firefox to start WebExtension backend?** Choose **Allow**. If you chose **Don't allow**, [The browser and MDM aren't connected](browser-help.md#linux-sandbox) says how to be asked again.
- **Chromium as a Snap** and **browsers installed as a Flatpak** (Zen's from Flathub, for one) can't reach MDM. MDM doesn't list them in **Add Mister Download Manager to your browser**.

What to do with one of those:

1. Install the browser from your distribution's own packages, or the browser maker's `.deb`, `.rpm` or tarball (Google Chrome's `.deb`, for one), or use Firefox, the Snap included. Then add the extension to it.
2. Or keep the browser and skip the extension: copy a download's link and MDM offers to download it (**Options → General → Offer to download links copied to the clipboard**, on at first). For a video, copy the page's address and paste it in **Tasks → Download video from a page**. See [Can I download without the browser extension?](https://misterdownloadmanager.com/faq/without-extension.html)

## Next steps

- [Browser integration: setting it up →](browser-integration.md#set-it-up)
- [The browser and MDM aren't connected →](browser-help.md)
- [Why doesn't MDM catch my downloads? →](guide-mdm-not-catching-downloads.md)
- [All how-to guides →](how-to.md)
