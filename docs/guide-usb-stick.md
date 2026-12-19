# Tutorial: carry MDM on a USB stick

[← Back to docs index](README.md)

The portable copy runs straight from a USB stick and keeps its list and settings there. With a few settings, it saves your downloads to the stick too.

## 1. Put MDM on the stick

1. Download `MisterDownloadManager-<version>-portable.zip` from [Releases](https://github.com/anefzaoui/misterdownloadmanager/releases).
2. Unzip it onto the stick, for example to `E:\MDM`.
3. Check that there is a `data` folder next to `misterdownloadmanager.exe`. That folder is what makes MDM portable. Don't delete it.
4. Run `misterdownloadmanager.exe` and pick your language.

## 2. Save downloads to the stick

By default, downloads go to the Downloads folder of the computer you're using. To keep them on the stick:

1. Open **Downloads → Options** and the **Save to** tab.
2. Under **Category**, choose **General**.
3. In **Default download directory for "General" category**, click **Browse** and choose a folder on the stick, for example `E:\Downloads`.
4. Click **OK**.

The other categories follow General's folder: Video saves to `E:\Downloads\Video`, Music to `E:\Downloads\Music` and so on. Only a category that has a folder of its own keeps it; choose each category under **Category** to check, and type a folder on the stick for any that shows another drive. See [Keep every category's folder inside one folder](guide-change-download-folder.md#one-parent-folder).

![Options, Save to: a category's folder](images/help/usb-save-to.webp)
*Point each category's folder at the stick.*

## 3. Use it

- Add downloads with **Add URL**, the clipboard (**Options → General → Offer to download links copied to the clipboard**) or the drop target (**Tasks → Show drop target**).
- The browser extension can't send downloads to a portable copy, because that needs the installer.
- Before you unplug the stick, quit MDM with **Tasks → Exit** so it saves everything. Closing the window only hides it in the tray.

## On another computer

Windows may give the stick another drive letter, such as `F:` instead of `E:`. The folders you set, and the downloads already in the list, still point at the old letter. Check **Options → Save to** and change the folders if needed. When you start a download from **Download File Info** into a folder that doesn't exist, MDM asks whether to create it; a download that starts without that window makes the folder without asking, if its drive is there.

## Next steps

- [Portable mode in detail →](portable.md)
- [All the ways to add a download →](adding-downloads.md)
- [Back to the docs index →](README.md)
