# How do I change where MDM saves downloads?

[← Back to docs index](README.md)

MDM saves each download in its category's folder: Compressed, Documents, Music, Programs, Video, Torrents or General. At first they are all in your Downloads folder: `Downloads\Compressed`, `Downloads\Documents`, `Downloads\Music`, `Downloads\Programs`, `Downloads\Video` and `Downloads\Torrents`, and General's downloads go to `Downloads` itself. To change one, open **Options → Save to**, choose the category, type a new folder in its **Default download directory** box (or click **Browse**) and click **OK**.

To move them all at once, change General's folder: every category that has no folder of its own lives inside it ([below](#one-parent-folder)). To put every download in one folder, with no folder per category, tick **Save every download in "General" category's folder** ([below](#one-folder)).

## Change a category's folder

1. Open **Downloads → Options** (or **Options** on the toolbar) and go to the **Save to** page.
2. Choose the category at the top, for example **Video**.
3. In **Default download directory for "Video" category**, type the folder, or click **Browse** to pick it.
4. Click **OK**.

![Options, Save to, with the category and its folder ringed](images/help/howto-save-to.webp)
*1 the category, 2 its folder.*

New downloads of that category go there. Downloads already in the list stay where they are.

## Keep every category's folder inside one folder {#one-parent-folder}

For example: everything under `D:\Downloads`, with videos in `D:\Downloads\Video`, music in `D:\Downloads\Music` and so on.

1. Open **Downloads → Options** and go to the **Save to** page.
2. Under **Category**, choose **General**.
3. In **Default download directory for "General" category**, type `D:\Downloads`, or click **Browse** to pick it.
4. Click **OK**.

General's folder holds the folder of every category that has no folder of its own. With `D:\Downloads`, Compressed saves to `D:\Downloads\Compressed`, Documents to `D:\Downloads\Documents`, Music to `D:\Downloads\Music`, Programs to `D:\Downloads\Programs`, Video to `D:\Downloads\Video` and Torrents to `D:\Downloads\Torrents`. A category of your own goes to a folder named after it, such as `D:\Downloads\Books`. General's own downloads go to `D:\Downloads` itself.

A category that has a folder of its own keeps it. It has one when you typed a folder for it on this page, or when you picked another folder for one of its downloads in **Download File Info** while **Remember this path for "…" category** was ticked (it is, unless you turned it off). So after you change General's folder, check each category: choose it under **Category** and look at its **Default download directory** box. If it shows a folder outside the new one, type the folder you want for it, for example `D:\Downloads\Video`.

Changing General's folder makes no folders by itself. A category's folder inside it is made when the first download of that category is saved there: a download that starts without **Download File Info** (for example one added from the [command line](command-line.md) with `/n`) makes it without asking, if its drive is there; from **Download File Info**, **Start Download** first asks in a **Create folder** window whether to create it: **Yes** creates it and starts, **No** goes back to **Download File Info**. MDM makes every category's folder at once only at its first start, and again when you add a category or bring back a deleted built-in one (a portable copy never does).

This is not the same as **Save every download in "General" category's folder**: that one saves every download straight into General's folder, with no Video or Music folder inside it.

## Save everything in one folder {#one-folder}

1. On the **Save to** page, choose **General** and set its folder.
2. Tick **Save every download in "General" category's folder**.
3. Click **OK**.

Every new download then goes to that one folder, whatever its category: from the browser, **Add URL**, batch downloads, videos and torrents alike. No folder is made for each category. The categories still sort the list. While it is ticked, the other categories' **Default download directory** box shows General's folder, greyed; their own folders come back when you untick it.

## Save downloads to an external drive {#external-drive}

Set General's folder to a folder on the drive, for example `E:\Downloads`, as [above](#one-parent-folder): every category without a folder of its own then saves there, in `E:\Downloads\Video`, `E:\Downloads\Music` and so on. To send only one category to the drive, set that category's folder instead. Keep the drive plugged in while MDM downloads to it. To carry MDM itself on the drive too, see [Carry MDM on a USB stick](guide-usb-stick.md).

## Why is the download folder greyed out? {#greyed}

**Save every download in "General" category's folder** is ticked on the **Save to** page. Every download then goes to General's folder, so only General's folder can be changed: choose **General** under **Category** to change it, or untick the box to give each category its own folder again.

## Why did a download go to another folder? {#other-folder}

- **Its type put it in another category.** A ZIP goes to Compressed, a video to Video, a PDF to Documents. **Download File Info** shows the category and the folder before the download starts; choose another category there, or another folder.
- **You picked another folder once.** With **Remember this path for "…" category** ticked in **Download File Info**, the folder you picked became that category's folder. Look at the category on the **Save to** page and type the folder you want.
- **Every download goes to one folder.** **Save every download in "General" category's folder** is ticked ([above](#one-folder)).
- **MDM couldn't write to the folder.** MDM saved the download in another place and said so in a window with **Use this folder from now on**, **Change...** and **Open folder**. See [MDM saved something in another folder](troubleshooting.md#helpers-folder).

## Choose the folder for one download

**Download File Info** has a **Save to** box for each download. Pick another folder there. With **Remember this path for "…" category** ticked, that folder becomes the category's folder from then on; untick it to use the folder only this once. Picking the folder the category has already changes nothing.

## Make a category of your own

1. On the **Save to** page, click **New**.
2. Give it a name, the file types it takes (such as `EPUB MOBI`), and its folder. **Sites** limits it to files from some sites, if you like.
3. Click **OK**.

**Edit...** changes the selected category; the built-in ones can be renamed, retyped or deleted too. **Restore the built-in categories** brings them back as they came.

To delete a category, right-click it in the main window's categories pane and choose **Delete**. MDM asks what happens to its downloads: **Move its downloads to General**, or **Remove its downloads from the list**. Their files stay where they are. General and Torrents can't be deleted.

## Move or rename a download

Right-click it in the list and choose **Move/Rename**. See [How do I rename a download, or move it to another folder?](guide-rename-or-move-download.md)

## Next steps

- [Save to: every setting →](options-save-to.md)
- [Categories in the download list →](download-list.md#categories)
- [Rename or move a download →](guide-rename-or-move-download.md)
- [Carry MDM on a USB stick →](guide-usb-stick.md)
- [All how-to guides →](how-to.md)
