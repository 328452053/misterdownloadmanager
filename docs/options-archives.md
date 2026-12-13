# Options: Archives

[← Back to Options](options.md)

The **Archives** page of **Options** sets what happens to ZIP, 7Z, RAR, TAR, GZ and XZ archives when their download completes (tested, extracted, moved to the Recycle Bin), which program extracts them, and how [Link grabber](link-grabber.md) looks links up. Open **Downloads → Options** and click the **Archives** tab (the last on the second row).

![Options on its Archives page: extracting archives when they are downloaded, and Link grabber's look-ups](images/help/options-archives.webp)
*Archives: extract when downloaded, and where the files go.*

## Extract archives automatically after download {#extract}

**Extract archives when their download completes** extracts every archive downloaded, as soon as it (or a split archive's last volume, such as `.part3.rar` or `.7z.003`) is in. Off by default. A file already there is kept: the new one is numbered. A Link grabber package has its own **Extract when done**, which this box doesn't change.

![Options, Archives: Extract archives when their download completes, and Then move the archives to the Recycle Bin](images/help/archives-extract.webp)
*Tick Extract archives when their download completes.*

## Delete the archive after extracting {#delete-after-extract}

**Then move the archives to the Recycle Bin** (**Then move the archives to the Trash** on macOS and Linux) moves the archive away after a successful extraction only. Off by default. It is also the default of a new Link grabber package's **Delete archives after extracting**.

## Check archives for damage when they finish {#test-archives}

**Test archives when their download completes, up to 4 GB** is on by default. A ZIP, 7z or RAR archive (a split one once its last volume is in) is read back and every file in it checked before its download counts as done, with the 7-Zip named below (a ZIP without 7-Zip by MDM itself). Change the size in its box. A larger archive isn't tested by itself, as a test reads the whole file: right-click → **Test archive** tests it. A damaged ZIP's damaged files are downloaded again; any other damaged archive is offered for **Redownload**. See [Testing archives](link-grabber.md#testing-archives).

## Extract into a folder or not {#extract-into}

**What an archive holds goes** decides where extracted files go:

- **Into a folder named after it, when it holds several things** (the default): a single file comes out beside the archive, several go into a folder named after it.
- **Always into a folder named after it**.
- **Straight into the archive's folder**.

![Options, Archives: What an archive holds goes, and its choice](images/help/archives-into.webp)
*Into a folder named after the archive, or straight beside it.*

## 7-Zip for 7z and RAR archives {#seven-zip}

The page says whether **7-Zip** was found. ZIP, TAR, GZ and XZ need nothing more; 7z and RAR archives need 7-Zip, unless they are extracted in place with HatchZip. MDM also finds the 7-Zip inside PeaZip and NanaZip's command line.

- **Use another program...** chooses the 7-Zip command line program yourself (`7z.exe` of a portable copy, or of another archiver). A program that isn't 7-Zip's command line is refused, and the page says so.
- **Find 7-Zip automatically** goes back to the one MDM finds.

See [Extracting archives](link-grabber.md).

## Extract without needing double the space {#hatchzip}

**Extract in place with HatchZip: only the files need room** removes the archive while its files come out, so only they need room on the drive. Off by default; greyed, with **(hatchzip.dev, not installed)**, when HatchZip isn't installed. Use it for an archive about as large as the drive's free space. See [In place with HatchZip](link-grabber.md#in-place-with-hatchzip).

## Passwords for encrypted archives {#archive-passwords}

**Archive passwords...** keeps the passwords tried on an encrypted archive before MDM asks you, one per line; the one that fits moves to the top. A package's own password is never added by itself. They are kept in the system's keychain and never go into an exported settings file. See [Archive passwords](link-grabber.md#archive-passwords).

![Options, Archives: the Archive passwords button](images/help/archives-passwords.webp)
*Archive passwords...: the passwords tried before MDM asks.*

## Link grabber: look links up when they arrive {#grabber-check}

**Look links up when they arrive (name, size, online)** makes Link grabber ask each server about its file as soon as the link comes in: its name, its size and whether it is online. On by default. Untick it to add links without asking their servers first.

## Link grabber: hide web pages {#grabber-hide-pages}

**Hide web pages** is the default of Link grabber's own box of the same name: on, the links that lead to web pages rather than files are left out of its list.

## Click'n'Load from link sites {#clicknload}

**Accept Click'n'Load from web pages (port 9666)** lets a link site's Click'n'Load button send its links to MDM's Link grabber. Off by default. Turn it on for sites that offer Click'n'Load; MDM then listens on this computer only, on port 9666. See [Click'n'Load](link-grabber.md#clicknload).

![Options, Archives: Link grabber's settings, Look links up when they arrive, Hide web pages and Accept Click'n'Load from web pages](images/help/archives-grabber.webp)
*Link grabber's look-ups, and Click'n'Load from link sites.*

## How deep Link grabber reads a folder {#grabber-folders}

**Folders: 3 levels deep, types:** says how many levels of subfolders Link grabber reads when you give it an FTP folder or a web server's folder listing (0 to 10; 0 is the folder's own files), and which file types it keeps from them, written as on the [File types](options-file-types.md) page (`ISO ZIP R0*`); empty keeps every type. See [Folders](link-grabber.md#folders).

## Next

- [Options: Remote →](options-remote.md)
- [All the Options pages](options.md)
