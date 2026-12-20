---
name: Windows, Mac and Linux
title: Download manager for Windows, Linux and macOS
headline: Made for Windows, Linux and the Mac.
line: Runs on Windows 10 and 11, installed or portable, on Linux, and on macOS (Apple Silicon and Intel).
lede: MDM is built for 64-bit Windows 10 and 11, as an installer, a portable copy or a plain zip, and for Linux, checked on four desktops. Builds for macOS come with every release too.
description: Mister Download Manager runs on Windows 10 and 11, installed or portable, with Linux (AppImage, .deb, .rpm, .tar.gz) and macOS (.dmg) builds.
group: app
order: 340
since: 0.1.0
shot: /assets/screens/main-light.webp
shot_alt: The main window on Windows 11: the toolbar, the categories on the left and the download list on the right
where: The download page: pick your system's file
help: getting-started.md#choose-a-download
---

## Windows: three ways to have it

On 64-bit Windows 10 and 11, MDM is the stable, recommended build. The [download
page](/download.html) offers three files:

- **The installer** (`setup.exe`), the one to pick unless you have a reason not to. It installs
  for you alone without administrator rights, or for everyone, and can set up browser
  integration and open `.torrent` files and magnet links with MDM.
- **The portable copy** (`portable.zip`), which runs from any folder.
- **The plain zip** (`x64.zip`), the same programs without an installer.

**Help → Check for updates → Update now** downloads a new version, checks its signature, puts it
in place and restarts, for the setup and both zips.

## Windows on ARM and 32-bit Windows

From version 0.6.0, the three files come for two more kinds of PC, with the processor
in their names: **Windows on ARM** (`setup-arm64.exe`, `portable-arm64.zip`, `arm64.zip`), for
PCs with a Snapdragon or another ARM processor, which then run MDM without Windows translating it;
and **32-bit Windows 10** (`setup-x86.exe`, `portable-x86.zip`, `x86.zip`). **Update now** keeps
each copy on its own processor's files. MDM downloads yt-dlp's own build for each, and every Windows download, ARM64 and 32-bit
included, brings MDM's own ffmpeg for its processor. Linux gets its
four files for 64-bit ARM computers too (`linux-arm64`).

## Portable: everything in one folder

Unzip the portable copy anywhere, a USB stick included. The download list, the settings, the
video helpers and torrent data stay in a `data` folder next to the program, and nothing is
written to the registry. Two things need the installer instead: starting with Windows, and
taking downloads from the browser, since both go through the registry. [Carry MDM on a USB
stick](guide-usb-stick.md) shows the set-up.

## Mac and Linux: what you get

For Linux on x86-64 (and ARM64 from version 0.6.0): an AppImage for most
distributions, a `.deb` for Ubuntu, Debian, Mint and Pop!_OS, an `.rpm` for Fedora, openSUSE and
RHEL, and a `.tar.gz` of the plain programs. For macOS 11 and later, on Apple Silicon or Intel,
`.dmg` files. Please [tell me how it went](https://github.com/anefzaoui/misterdownloadmanager/issues/new/choose), good
or bad.

There, MDM connects itself to your browsers at each start, has its tray icon, follows the
system's light or dark look and uses the system's fonts and ffmpeg. Running downloads show their
progress on MDM's icon, as on the Windows taskbar: in the macOS Dock, and in Linux docks that
can show it (Ubuntu Dock, Dash to Dock, KDE Plasma's task manager). The Mac app isn't notarized
by Apple yet, so macOS asks before its first start: right-click it and choose **Open** (on
macOS 15 and later, **System Settings → Privacy & Security → Open Anyway**). A `.deb` or `.rpm`
update opens in the system's installer. A few parts work only on Windows, and the help says so
where it matters.

## Linux, checked on four desktops

Linux isn't experimental any more, since version 0.5.0: every change is checked on a Linux
desktop as well as on Windows. GNOME, KDE Plasma, Xfce and Cinnamon were checked window by window: the tray icon and
its menu, **Minimize to the notification area**, Dark Mode support following the desktop, and the
browsers handing downloads over (Ubuntu's Snap Firefox, Google Chrome and Brave). A Wayland
session runs MDM through XWayland, so menus open under their titles, on tiling compositors such
as sway too. The `.deb` and `.rpm` were installed in clean Ubuntu 24.04, Debian 12 and Fedora 45
systems and bring everything MDM needs; from the AppImage or the `.tar.gz`, a missing library is
named at start with the command that installs it. **Update now** asks the package manager which
package MDM is.

![MDM's main window on Ubuntu 24.04's GNOME desktop: the categories and a list of downloads, each with the desktop's icon for its type](images/main-linux.webp)
*On Ubuntu's GNOME desktop, with the desktop's own file icons.*

What's left: the Flatpak Firefox isn't checked yet; screen readers (Orca) don't read MDM's
windows on Linux yet; and native Wayland windows can't place menus, so XWayland stays the
default. The macOS builds are made and tested by GitHub Actions, not yet on a
Mac of mine.

## On a phone: Android

<!--@coming 0.6.0-->

MDM runs on Android phones and tablets (Android 8.0 or later) from version 0.6.0, as an APK
from GitHub, with everything. A Google Play edition, without downloads from YouTube, follows
when its listing is public. The [Android app's page](/android.html) shows it screen by screen.

## Smaller Mac downloads, lighter Linux updates

<!--@coming 0.5-->

The Mac gets two smaller downloads, one for Apple Silicon and one for Intel, instead of one
universal `.dmg` of 80 MB. From 0.2.4 or older, update the Mac once by hand: **Download** in
**Check for updates** opens the release, where you pick your Mac's file. The AppImage can update
through AppImageLauncher, Gear Lever and AppImageUpdate, which fetch only the parts that changed.
Linux can draw with Vulkan and macOS with Metal, from **View → Draw with**, while OpenGL stays the
default there. In a Wayland session, MDM runs through XWayland so its menus open where you click.

<!--@coming 0.6.0-->

## Pop-ups wait while you play

While a full-screen game, video or presentation is on, or the screen is locked, MDM's windows
wait and show when you are back. Full-screen detection differs from one system to the next, so
it works best on Windows.

## When a graphics driver draws MDM wrongly

Some graphics drivers draw MDM's windows as coloured triangles or black blocks without failing,
so MDM can't notice. **View → Draw with → Software** draws them with the processor instead, on
Windows and Linux, from the next start. When the window can't be read at all, start MDM once with
`--software-drawing`. A software start that fails is remembered, and MDM draws the usual way again.

## On the Mac and in Linux docks

On macOS, MDM can wait in the Mac's menu bar, where a right-click lists
downloads with their percentage, and the Dock shows their progress. Linux docks that can draw
progress show it too.

## A setup that checks MDM can run

The Windows setup tests that MDM starts. If a Microsoft component is missing, it says so in
plain words and offers Microsoft's own installer, checked as signed by Microsoft. On a server or
virtual machine without a graphics card, MDM offers a lighter software renderer (a one-time
download).

## One window for the first start

Language, video helpers and the browser add-on are steps of one **Welcome** window.

## The files for more computers

Files for Windows on ARM, 32-bit Windows 10 and Linux on ARM come with this version. They are
there for you to try. MDM also starts on the very first Windows 10 and on older graphics cards.
