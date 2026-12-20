# Install MDM on Fedora or openSUSE

[← Back to docs index](README.md)

On Fedora, RHEL and its rebuilds, install the `.rpm` package: it brings the libraries MDM needs and adds MDM to your applications menu.

## Install on Fedora

1. On [the Releases page](https://github.com/anefzaoui/misterdownloadmanager/releases/latest), download `MisterDownloadManager-<version>-linux-x86_64.rpm` (`...-linux-arm64.rpm` on an ARM64 computer).
2. Open a terminal in the folder you saved it to (usually `~/Downloads`) and run `sudo dnf install ./MisterDownloadManager-*-linux-x86_64.rpm`.
3. Start **Mister Download Manager** from your applications menu.

MDM isn't in Fedora's or openSUSE's own repositories, so `sudo dnf install misterdownloadmanager` alone finds nothing.

## On openSUSE

The `.rpm` is built and checked on Fedora, and it asks for the libraries by Fedora's package names. On openSUSE, try it with `sudo zypper install ./MisterDownloadManager-*-linux-x86_64.rpm`; if zypper can't find a package it asks for, use [the AppImage](linux-appimage.md) instead, which needs no installing.

## Connect your browser {#browser}

MDM connects itself to the browsers installed on your computer each time it starts (the .rpm also installs the browsers' helper files for everyone, in `/etc` and `/usr/lib`). Then add the extension to each browser:

1. Start MDM once. Its **Add Mister Download Manager to your browser** window lists the browsers it found; **Add the extension** opens the store's page in that browser.
2. In Firefox, click **Add to Firefox** on [the add-on's page](https://addons.mozilla.org/firefox/addon/mister-download-manager/). In Chrome, Brave, Edge, Opera or Vivaldi, click **Add to Chrome** on [the extension's page in the Chrome Web Store](https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp).
3. Click a download link in the browser: MDM opens **Download File Info**.

A browser installed as a **Flatpak**, or **Chromium as a Snap**, can't reach MDM: install the browser from your distribution's packages or from its maker's site instead. See [Flatpak and Snap browsers](browser-help.md#linux-sandbox).

## Update

**Help → Check for updates** says when a newer version is out. **Update now** downloads the new `.rpm`, checks it, and opens it in your system's package installer, which asks for your password. Your list and settings stay as they are.

## Uninstall

```sh
sudo dnf remove misterdownloadmanager
```

Your list and settings stay in `~/.local/share/misterdownloadmanager`. See [Uninstall on Linux](getting-started.md#uninstall-linux).

## Next steps

- [Which Linux file for which distribution →](linux.md)
- [Your first download →](guide-first-download.md)
- [All how-to guides →](how-to.md)
