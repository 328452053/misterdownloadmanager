---
title: Is Mister Download Manager safe?
description: Is Mister Download Manager safe to install? What is in it and what isn't, where to get it, how to check that your copy is the one we published, and what to do when an antivirus, Windows or macOS warns about it.
lede: What is in MDM and what isn't, how to check that your copy is ours, and what to do when an antivirus, Windows or macOS warns.
priority: 0.5
---

## In short {#in-short}

Yes, when it comes from [this site](/download.html) or the project's [GitHub Releases]({{REPO}}/releases). MDM has no adware, no spyware, no bundled offers and no tracking. Its whole source code is public, every release is built from that code on GitHub's servers, and each release lists the SHA-256 checksum of every file, so you can check that your copy is the one we published. When an antivirus flags it, it is almost always an antivirus's guess about a new program, not a known virus: [check your copy](#check), then [report the false alarm](#antivirus).

## What is in MDM, and what isn't {#what-is-in-it}

- **No adware, spyware, bundled offers or tracking.** The Windows installer installs MDM and nothing else, except that when the PC lacks Microsoft's Visual C++ runtime (or has a damaged one) it offers to download it from Microsoft and install it, and Windows asks your permission first. MDM has no accounts, no analytics and no telemetry: see the [privacy policy](/privacy.html).
- **Open source.** The whole source code is [on GitHub]({{REPO}}) under the GNU GPL, version 3, so anyone can read what MDM does.
- **Built in public.** Every release is built from that source code by GitHub Actions, on GitHub's servers, never on a personal computer, with [every build's log]({{REPO}}/actions) there to see.
- **Its helpers are checked before they run.** The yt-dlp that MDM downloads for videos is checked against its developers' signing key, and ffmpeg against its published checksums.
- **Its doors stay shut until you open them.** The automation API, the remote control and aria2 RPC are off by default, and the browser helper answers only MDM's own extension.

How security problems are reported and handled: [Security](/security.html).

## Get it from the right place {#where}

Download MDM only from [misterdownloadmanager.com](/download.html) or the project's [GitHub Releases]({{REPO}}/releases). The Chrome Web Store and Firefox Add-ons have only the browser extension. Community packages, such as the AUR's, are made by volunteers, not by us: [see which ones](/press.html#available-on). Copies on other download sites, cloud drives or in chat groups aren't ours, and a "cracked" or "pro" MDM is never ours: MDM is free, there is nothing to unlock.

## Check that your copy is ours {#check}

1. From the release, download `SHA256SUMS.txt`, the SHA-256 checksum of every file (for the Android APKs, `MisterDownloadManager-<version>-android-SHA256SUMS.txt`).
2. Get your file's checksum, with the downloaded file's name in place of `<file>`: on Windows, in PowerShell, `Get-FileHash <file>` (or `certutil -hashfile <file> SHA256`); on Linux, `sha256sum <file>`; on macOS, `shasum -a 256 <file>`.
3. Compare it with the same file's line in `SHA256SUMS.txt` (capital or small letters don't matter).

If they match, it is the file we published. To be sure the list itself is ours, check its signature, `SHA256SUMS.txt.sig`, with MDM's release key: see [Check your download](/download.html#check-your-download). If the checksum doesn't match, or the copy came from anywhere else, don't run it: delete it and [tell us]({{REPO}}/issues).

## When an antivirus flags MDM {#antivirus}

It is most likely a false alarm. Some antivirus programs judge a program they don't know by an educated guess, not by a known virus. Detection names such as `Malware.AI`, `Gen:`, `ML` or `HEUR:` mean such a guess. Kaspersky's `UDS:` names come from its cloud, which judges a file by its metadata and statistics ([Kaspersky's own description](https://media.kaspersky.com/en/business-security/enterprise/Kaspersky_Security_Intelligence_Services_Threat_Intelligence_Services.pdf)); one such flag on MDM is [#3230]({{REPO}}/issues/3230). What antivirus programs flag most is a new download few people have run yet, from a small project, without a publisher's signature; MDM's installer isn't code-signed yet. On VirusTotal, a handful of engines flagging a new setup while most stay clean is the usual sign of a false positive.

What to do:

1. [Check that your copy is ours](#check).
2. Report the file to your antivirus as a false positive: [Microsoft Defender](https://www.microsoft.com/en-us/wdsi/filesubmission), [Malwarebytes](https://help.malwarebytes.com/hc/en-us/articles/31589211404571-Report-a-false-positive-to-Malwarebytes-Support), [Avast](https://www.avast.com/report-false-positive), [AVG](https://www.avg.com/en-ww/report-false-positive), [Bitdefender](https://www.bitdefender.com/consumer/support/answer/29358/), [Kaspersky](https://support.kaspersky.com/1870), [ESET](https://support.eset.com/en/kb141).
3. [Tell us on GitHub]({{REPO}}/issues) which antivirus it was, the detection's name and the file, so we can report it too.
4. If your antivirus quarantined MDM, restore it and add an exception for its folder.

## When Windows warns {#windows}

Each new version is new to Windows, and the installer isn't code-signed yet, so SmartScreen may show **Windows protected your PC** until enough people have run it. Choose **More info**, check that the file is `MisterDownloadManager-{{VERSION}}-setup.exe`, then **Run anyway**. How code signing will be done: the [code signing policy](/code-signing-policy.html).

## When macOS asks {#mac}

The Mac app isn't notarized by Apple yet, so macOS asks before its first start, and on macOS 15 and later you allow it once in **System Settings → Privacy & Security → Open Anyway**. Step by step, with pictures: [Install MDM on a Mac](/help/guide-install-mac.html).

## Found a security problem? {#report}

Please tell us privately first, with GitHub's **Report a vulnerability** form: see [Security](/security.html).
