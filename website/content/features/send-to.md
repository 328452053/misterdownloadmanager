---
name: Send to
title: Send a download to your phone or another computer
headline: Right-click. It downloads over there.
line: Hand a download to your phone or another computer on your network, from the right-click menu.
lede: Found a big file on your computer that you want on your phone? Right-click it, choose Send to, and pick the device. It downloads there, or the finished file is handed over. Nothing goes through the internet.
description: Send a download from Mister Download Manager to your phone or another computer on the same network: right-click, Send to, pick the device. Paired once with a code; no account, no cloud.
group: network
order: 232
since: 0.6
where: Right-click a download → Send to
help: remote-control.md#send-downloads-to-a-phone-or-another-computer
---

<!-- slot send-to/F40: clip send-to-menu.webm/.mp4 + still send-to-menu.webp (8 s: right-click a download, Send to the paired phone, the phone's list shows it start). Alt: "The right-click menu of a download with Send to open and a phone's name in it" -->
<!-- slot send-to/F40: shot send-to-pair.webp, light and dark (the pairing window with the code). Alt: "Pair a device: the code the other device shows, and the list of devices found on the network" -->

## What it does for you

You add a download on your computer. You want the file on your phone, or on a second computer.
Right-click the download and choose **Send to**, then the device's name. That's all.

- A download that is **still running** goes to the other device as its address. It starts there at
  once, so the phone does the downloading, not your computer.
- A download that is **finished** goes as the file itself. If the Wi-Fi drops, sending it again
  goes on where it stopped, and the file is checked at the end.
- A **torrent** goes as its magnet link.
- A **video** is downloaded on your computer first, then the file is sent. The other device
  needs nothing extra for videos.

**Download File Info** and **Download video** have a **Send to** button too, so you can send a
file before it starts here.

## Pair once, with a code

1. On the other device, turn on its remote control and choose **Pair a device...**. It shows a
   short code.
2. On your computer, open **Options → Remote → Send to devices...**. The MDMs on your network
   are listed under **Found on this network**. Click one, and type the code.
3. From then on, **Send to** lists it. Sending needs no remote control of its own: only the
   device that receives has to have it on.

If your network blocks finding devices (guest Wi-Fi and some office networks do), type the
device's address instead. **Options → Remote** on that device shows it.

## Safe by design

The code never travels over the network. Both sides use it to prove they know it, and each
remembers the other's certificate. Someone else on the network can't pair in, and if a paired
device's certificate ever changes, MDM stops and says so. A paired device can hand you a file or
add a download. It can't see, pause or remove your other downloads.

To unpair, select the device in **Send to devices...** and click **Remove**.

## The limits, plainly

- **Same network only.** Send to works between devices on the same local network. It is not
  made for reaching your home from far away.
- **The phone side is [the Android app](/android.html).** Without it, send from one computer to
  another.
- **Two editions on the phone.** The Google Play edition never downloads from YouTube, so when
  you send it a YouTube link, your computer downloads the video itself and hands the file over.
  The phone never contacts YouTube.
- Only the other MDM's own pairing is accepted. A phone's web browser or the browser add-on keeps
  what it had (add a link, pause, start) and can't hand over files.

To control MDM from a phone without installing anything on it, see
[Remote control](/features/remote.html).
