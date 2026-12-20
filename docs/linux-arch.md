# Install MDM on Arch Linux, Manjaro or CachyOS

[← Back to docs index](README.md)

MDM has no package of its own for Arch: no package in Arch's repositories and no AUR package made by MDM's author. On Arch, Manjaro, EndeavourOS, CachyOS and the other Arch-based systems, use one of the two files every release has that need no package manager:

- **The AppImage** (`...-linux-x86_64.AppImage`): one file, which updates itself. See [The AppImage](linux-appimage.md).
- **The `.tar.gz`** (`...-linux-x86_64.tar.gz`): the plain programs in a folder. Unpack it anywhere and run `misterdownloadmanager` in it. **Update now** replaces the programs in that folder.

The AppImage and the `.tar.gz` don't bring the system's libraries: if one MDM needs is missing (such as `libxkbcommon-x11`), MDM names it, on the terminal and in a message box, with the command that installs it. See [The setup or MDM won't start](troubleshooting.md#the-setup-or-mdm-wont-start).

## AUR packages made by others

The AUR has packages other people made from MDM's releases (search the AUR for `misterdownloadmanager`). They aren't made or checked by MDM's author: read a package's `PKGBUILD` before installing it, as for any AUR package. Installed that way, MDM's **Update now** leaves updating to your system's updates.

## Helpers for videos

For YouTube, yt-dlp needs a JavaScript runtime: MDM downloads Node.js itself, or uses one you install with `sudo pacman -S nodejs` (or `deno`). See [A JavaScript runtime for YouTube](video.md#javascript-runtime).

## Connect your browser {#browser}

MDM connects itself to the browsers installed on your computer each time it starts (the AppImage and the `.tar.gz` write the browsers' helper files in your home folder). Then add the extension to each browser:

1. Start MDM once. Its **Add Mister Download Manager to your browser** window lists the browsers it found; **Add the extension** opens the store's page in that browser.
2. In Firefox, click **Add to Firefox** on [the add-on's page](https://addons.mozilla.org/firefox/addon/mister-download-manager/). In Chrome, Brave, Edge, Opera or Vivaldi, click **Add to Chrome** on [the extension's page in the Chrome Web Store](https://chromewebstore.google.com/detail/mister-download-manager/ejoleppdfgjdndddcjoehopknmlglojp).
3. Click a download link in the browser: MDM opens **Download File Info**.

A browser installed as a **Flatpak**, or **Chromium as a Snap**, can't reach MDM: install the browser from your distribution's packages or from its maker's site instead. See [Flatpak and Snap browsers](browser-help.md#linux-sandbox).

## Next steps

- [Which Linux file for which distribution →](linux.md)
- [Uninstall on Linux →](getting-started.md#uninstall-linux)
- [All how-to guides →](how-to.md)
