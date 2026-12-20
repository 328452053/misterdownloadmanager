# Run MDM on Linux with the AppImage

[← Back to docs index](README.md)

The AppImage is MDM in one file that runs on most distributions, without installing and without an administrator password. It updates itself.

## Run it

1. On [the Releases page](https://github.com/anefzaoui/misterdownloadmanager/releases/latest), download `MisterDownloadManager-<version>-linux-x86_64.AppImage` (`...-linux-arm64.AppImage` on an ARM64 computer).
2. Make it executable: in your file manager, open its **Properties** and allow it to run as a program, or in a terminal run `chmod +x MisterDownloadManager-*-linux-x86_64.AppImage`.
3. Double-click it, or run it from the terminal: `./MisterDownloadManager-*-linux-x86_64.AppImage`.

Keep it in a folder of its own, such as `~/Applications`: MDM's updates replace the file where it is.

The AppImage doesn't bring the system's libraries: if one MDM needs is missing (such as `libxkbcommon-x11`), MDM names it, on the terminal and in a message box, with the command that installs it. Run from a terminal, it also says why when it doesn't start.

## Connect your browser {#browser}

MDM connects itself to the browsers installed on your computer each time it starts (the AppImage writes the browsers' helper files in your home folder). Then add the extension to each browser:

1. Start MDM once. Its **Add Mister Download Manager to your browser** window lists the browsers it found; **Add the extension** opens the store's page in that browser.
2. In Firefox, click **Add to Firefox** on [the add-on's page](https://addons.mozilla.org/firefox/addon/mister-download-manager/). In Chrome, Brave, Edge, Opera or Vivaldi, click **Add to Chrome** on [the extension's page in the Chrome Web Store](https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp).
3. Click a download link in the browser: MDM opens **Download File Info**.

**Firefox as a Snap** (Ubuntu's own Firefox, Kubuntu's too) works: the first time the extension calls MDM, the desktop asks **Allow Firefox to start WebExtension backend?** Choose **Allow**.

A browser installed as a **Flatpak**, or **Chromium as a Snap**, can't reach MDM: install the browser from your distribution's packages or from its maker's site instead. See [Flatpak and Snap browsers](browser-help.md#linux-sandbox).

## Update

**Help → Check for updates → Update now** downloads the new AppImage, checks it and replaces the file. AppImage tools (AppImageLauncher, Gear Lever, AppImageUpdate) can update it too: each release has its `.AppImage.zsync` file, so they download only the parts that changed.

## Remove it

Delete the AppImage. Your list and settings stay in `~/.local/share/misterdownloadmanager`, with the browsers' helper files: see [Uninstall on Linux](getting-started.md#uninstall-linux) to remove those too.

## Next steps

- [Which Linux file for which distribution →](linux.md)
- [Your first download →](guide-first-download.md)
- [All how-to guides →](how-to.md)
