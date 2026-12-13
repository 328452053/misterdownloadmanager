# Options: Remote

[← Back to Options](options.md)

The **Remote** page of **Options** lets your phone or another computer at home control MDM over the local network, pairs those devices, sends downloads to other MDMs, and answers programs made for aria2. Open **Downloads → Options** and click the **Remote** tab (the last on the first row). Nothing listens on the network until you turn it on.

![Options on its Remote page: the remote control's switch, where it listens, its status, the paired devices, Send to devices and aria2 RPC](images/help/options-remote-page.webp)
*Remote: phones and computers on your network, and programs made for aria2.*

## Control MDM from my phone {#remote-control}

**Let phones and computers on the local network control MDM** is off by default. Ticked, and after **OK**, a phone's or another computer's browser on your network opens MDM's page to add links, magnets and torrents, and to watch, pause and remove downloads.

1. Tick **Let phones and computers on the local network control MDM** and click **OK**.
2. Open **Options → Remote** again: **Status** says **On. On the phone, open this address:** and the address.
3. Click **Pair a device...** and scan its code with the phone's camera, or open the address and type the code.

The first time, the phone's browser warns about MDM's own certificate: its fingerprint is the one under **Status** (**Certificate (SHA-256)**). Only paired devices see or change anything. The whole walk-through is in [Control MDM from your phone](remote-control.md).

![Options, Remote: Let phones and computers on the local network control MDM, Listen on and Port](images/help/remote-on.webp)
*Tick it, click OK, then pair your phone.*

## Which address and port it listens on {#listen-on}

- **Listen on**: **Every local network address** (the default) listens on each private address of the computer (`192.168.x.x`, `10.x.x.x`, `172.16–31.x.x`, and IPv6's `fd…`), and follows them when you join another network. **This computer only (127.0.0.1)** listens on this computer alone. Or pick one address of one adapter, such as Tailscale's.
- **Port**: `8463` unless you change it (1024 to 65535). **Port … is used by another program: choose another.** under **Status** says when it is taken.

**Status** also says **Off: nothing on the network can reach MDM.**, **No local network now: it starts when the computer joins one.**, or why it couldn't start. Changes apply when you click **OK**. Don't make MDM reachable from the internet (a router's port forwarding); to reach it while away, use a VPN to your home network. See [Where it listens](remote-control.md#where-it-listens).

## Pair a phone, or remove a paired one {#paired-devices}

**Paired devices** lists each **Device**, when it was **Paired** and when it was **Last seen**.

- **Pair a device...** shows a QR code, the address and a code; a code works once, for ten minutes, and **New code** makes another. The window says **Done** when the device paired.
- **Remove** unpairs the selected device at once: it is refused from its next request on, without waiting for **OK**.

Lost your phone? Remove it here. To stop every device at once, untick the box at the top.

![Pair a device: a QR code, the address to open and the code to type on the phone](images/help/remote-pair.webp)
*Pair a device: scan the code, or open the address and type the code.*

## Send downloads to another computer or a phone {#send-to-devices}

**Send to devices...** pairs this MDM with other MDMs on your network, a phone's or another computer's, so you can hand them a download (right-click a download → **Send to**):

1. On the other device, turn on its remote control and click **Pair a device...**: it shows a code.
2. Here, click **Send to devices...**. The MDMs on this network are listed under **Found on this network**: click one, or type its **Address**.
3. Type the **Code** it shows and click **Pair**.

**Devices this MDM sends to** lists them; **Remove** forgets the selected one. See [Send downloads to a phone or another computer](remote-control.md#send-downloads-to-a-phone-or-another-computer).

![Send to devices: the devices this MDM sends to, those found on the network, and the address and code to pair with one](images/help/remote-send-to.webp)
*Send to devices: pair with another MDM to hand it downloads.*

## Use MDM as an aria2 RPC server (AriaNg) {#aria2-rpc}

**aria2 RPC...** lets programs made for aria2 (AriaNg, browser add-ons that send downloads to aria2, scripts, NAS tools) send their downloads to MDM. Beside the button, what it does now: **Off: no program can send downloads this way.** or **On at** its address.

- **Answer aria2 RPC calls**: off by default.
- **Port**: 6800 by default, aria2's own. If aria2 itself runs on this computer, choose another.
- **Also from the local network (Remote's Listen on)**: off, only programs on this computer can call it; on, also devices on your network, on the addresses **Listen on** gives.
- **Let web pages use it (AriaNg in a browser tab)**: off, a web page of another site can't call it. Tick it to use AriaNg in a browser tab.
- **Secret**: the RPC secret token every call carries. MDM makes a long random one; **Copy secret** copies it, **New secret** makes another, or type your own (at least 16 characters, no spaces).
- **Address**: what to give programs, such as `http://127.0.0.1:6800/jsonrpc`.

See [Use MDM as an aria2 RPC server](aria2-rpc.md).

![aria2 RPC: Answer aria2 RPC calls, its port, the local network and web pages, its secret and its address](images/help/remote-aria2.webp)
*aria2 RPC: the address and secret programs made for aria2 use.*

## Next

- [Export and import settings](options.md#export-and-import-settings)
- [All the Options pages](options.md)
