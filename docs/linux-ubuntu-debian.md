# Install MDM on Ubuntu, Linux Mint or Debian

[← Back to docs index](README.md)

On Ubuntu, Kubuntu, Linux Mint, Debian, Pop!_OS and the other Debian-based systems, install the `.deb` package: it brings the libraries MDM needs and adds MDM to your applications menu.

## Install

1. On [the Releases page](https://github.com/anefzaoui/misterdownloadmanager/releases/latest), download `MisterDownloadManager-<version>-linux-x86_64.deb` (`...-linux-arm64.deb` on an ARM64 computer).
2. Open a terminal in the folder you saved it to (usually `~/Downloads`) and run `sudo apt install ./MisterDownloadManager-*-linux-x86_64.deb`. The `./` matters: it tells `apt` to install this file rather than look for a package by that name.
3. Start **Mister Download Manager** from your applications menu.

MDM isn't in Ubuntu's or Debian's own repositories, so `sudo apt install misterdownloadmanager` alone finds nothing.

## Connect your browser {#browser}

MDM connects itself to the browsers installed on your computer each time it starts (the .deb also installs the browsers' helper files for everyone, in `/etc` and `/usr/lib`). Then add the extension to each browser:

1. Start MDM once. Its **Add Mister Download Manager to your browser** window lists the browsers it found; **Add the extension** opens the store's page in that browser.
2. In Firefox, click **Add to Firefox** on [the add-on's page](https://addons.mozilla.org/firefox/addon/mister-download-manager/). In Chrome, Brave, Edge, Opera or Vivaldi, click **Add to Chrome** on [the extension's page in the Chrome Web Store](https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp).
3. Click a download link in the browser: MDM opens **Download File Info**.

**Firefox as a Snap** (Ubuntu's own Firefox, Kubuntu's too) works: the first time the extension calls MDM, the desktop asks **Allow Firefox to start WebExtension backend?** Choose **Allow**.

A browser installed as a **Flatpak**, or **Chromium as a Snap**, can't reach MDM: install the browser from your distribution's packages or from its maker's site instead. See [Flatpak and Snap browsers](browser-help.md#linux-sandbox).

## Update

**Help → Check for updates** says when a newer version is out. **Update now** downloads the new `.deb`, checks it, and opens it in your system's package installer, which asks for your password. Your list and settings stay as they are.

## Uninstall

```sh
sudo apt remove misterdownloadmanager
```

Your list and settings stay in `~/.local/share/misterdownloadmanager`. See [Uninstall on Linux](getting-started.md#uninstall-linux) for what else stays and how to remove it.

## Next steps

- [Which Linux file for which distribution →](linux.md)
- [Your first download →](guide-first-download.md)
- [All how-to guides →](how-to.md)
