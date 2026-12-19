# How do I rename a download, or move it to another folder?

[← Back to docs index](README.md)

Before it starts, change the name or the folder in **Download File Info**. Afterwards, right-click the download in the list and choose **Move/Rename (Ctrl-M)**: a finished file is moved or renamed on disk, and a download that is stopped part-way takes its unfinished part along.

## Before the download starts

**Download File Info** opens for each new download, with the file's name and folder in two boxes:

1. Type the new name in **File name**, for example `report-2026.pdf`. Keep the extension.
2. Type another folder in **Save to**, pick one of the last folders you saved to from the arrow at its end, or click **...** to choose the folder and the name in the system's Save dialog.
3. Click **Start Download** or **Download Later**.

With **Remember this path for "…" category** ticked, the folder you picked becomes the category's folder for the next downloads too. Untick it to use the folder only for this download. See [How do I change where MDM saves downloads?](guide-change-download-folder.md)

## After it is added

1. Right-click the download in the list and choose **Move/Rename (Ctrl-M)**, or select it and press **Ctrl+M** or **F2**.
2. In the Save box that opens, pick the folder and type the name.
3. Click **Save**.

What happens depends on where the download is:

- **Finished:** the file is moved there, under its new name.
- **Not started yet:** it gets the new name and folder, and downloads there when it starts.
- **Stopped part-way:** its unfinished part moves along with it, and it resumes from where it stopped.
- **Downloading:** **Move/Rename** is greyed. Stop it first (**Stop Download**), then move it.

Select several downloads to move them together: MDM asks only for the folder, and each keeps its name.

Some downloads can be moved only once they are finished, and MDM says why if you try:

- **A torrent:** the torrent engine writes its pieces into the files where they are.
- **A video or an image gallery:** yt-dlp, ffmpeg or gallery-dl keep their unfinished files in its folder.

## Where is a download while it is downloading?

In the folder it is saved to, next to where the finished file will be: `disk.iso` downloads into `disk.iso.mdm.part`, with what MDM needs to resume it in `disk.iso.mdm.json` beside it. The part file has the file's whole size from the start, and the connections write straight into it. When the download is complete, the part file takes the file's own name. MDM has no temporary folder to set: **Options → Save to → Temporary directory** says **Not used: file parts are written next to the file**.

## Next steps

- [Change where MDM saves downloads →](guide-change-download-folder.md)
- [Delete a download and its file →](guide-delete-download-and-file.md)
- [The download list →](download-list.md)
- [All how-to guides →](how-to.md)
