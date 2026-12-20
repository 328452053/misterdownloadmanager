# Install MDM on Linux: which file for your distribution

[← Back to docs index](README.md)

MDM runs on 64-bit Linux (x86-64, and ARM64 from version 0.6.0) with a desktop session, X11 or Wayland. Every release on [the Releases page](https://github.com/anefzaoui/misterdownloadmanager/releases/latest) has four Linux files. Pick by your distribution:

| Your distribution | Take | Page |
|---|---|---|
| Ubuntu, Kubuntu, Linux Mint, Debian, Pop!_OS, Zorin | `...-linux-x86_64.deb` | [Ubuntu, Mint and Debian](linux-ubuntu-debian.md) |
| Fedora, RHEL and its rebuilds, openSUSE | `...-linux-x86_64.rpm` | [Fedora and openSUSE](linux-fedora-opensuse.md) |
| Arch, Manjaro, EndeavourOS, CachyOS | the AppImage or the `.tar.gz` | [Arch Linux](linux-arch.md) |
| Any other, or no administrator password | `...-linux-x86_64.AppImage` | [The AppImage](linux-appimage.md) |

On an ARM64 computer, take the file with `arm64` in place of `x86_64`.

The `.deb` and the `.rpm` bring the libraries MDM needs and put MDM in your applications menu. MDM is checked on Ubuntu 24.04, Debian 12 and Fedora, with GNOME, KDE Plasma, Xfce and Cinnamon.

MDM is not in your distribution's own repositories, and it has no package repository of its own yet: install the file from the Releases page. **Help → Check for updates** tells you when a newer version is out ([Updates](troubleshooting.md#updates)).

After installing, connect your browser: each page above ends with that step.

## Next steps

- [Getting started on Linux: the files, Wayland and the desktops →](getting-started.md#on-linux)
- [Uninstall on Linux →](getting-started.md#uninstall-linux)
- [The browser and MDM aren't connected →](browser-help.md)
