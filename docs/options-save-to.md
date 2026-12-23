# Options: Save to

[← Back to Options](options.md)

The **Save to** page of **Options** sets where downloads go: each category's file types and folder, one folder for everything, and how finished files are dated and marked. Open **Downloads → Options** and click the **Save to** tab.

![Options on its Save to page: a category, its file types and its folder](images/help/options-save-to.webp)
*Save to: each category's file types and folder.*

## Choose the category to change {#category}

**Category** picks the category whose settings show below it: **General**, **Compressed**, **Documents**, **Music**, **Programs**, **Video**, **Torrents** and your own. A new download goes to the category whose file types (and sites, when it has some) match it, and so to that category's folder; one that matches none goes to General.

## Make your own category {#new-category}

**New** makes a category of your own: its name, its file types, its sites and its folder. **Edit...** changes the selected one the same way. The built-in categories (Compressed, Documents, Music, Programs, Video) can be renamed, given other file types and deleted like your own; a renamed one keeps its folder. General and Torrents change only their folder.

For example, to send every ISO file to a folder of its own:

1. Click **New**.
2. Type a name (`Disk images`), the file types (`ISO IMG`) and choose the folder.
3. Click **OK**, then **OK** in Options.

The category also shows in the main window's categories tree, where right-click → **Properties** changes it later. See [Categories](download-list.md).

![Options, Save to: the Category list with its New and Edit buttons](images/help/saveto-new.webp)
*New makes a category; Edit... changes the selected one.*

## Only files from some sites {#category-sites}

**Sites** (in **New** and **Edit...**) limits a category to files from those sites, so the same file type from another site still goes to its own category. The site is the page you downloaded from (the browser's page, else the Referer it sent); a link with no page is matched by its own address. Separate the sites by spaces: `*.example.com` covers the site and every part of it, a plain `example.com` is that site alone (with or without `www.`), and an empty box takes files from every site. A magnet link or a file another device hands over has no site, so a category limited to sites never takes it.

## Get the built-in categories back {#restore-categories}

**Restore the built-in categories** brings back the built-in categories you renamed, retyped or deleted, as they were shipped: their names, file types and folders. It asks first, naming them. Your own categories, General and Torrents stay as they are, and downloads already moved to General stay there.

## Which file types go to a category {#category-file-types}

**Automatically put in "…" category the following file types** lists the file extensions that go to the chosen category, separated by spaces. A built-in category whose list you never changed gains the types a new version adds; one you edited stays as it is.

## Change where a category's downloads are saved {#category-folder}

**Default download directory for "…" category** is the category's folder. Type a path, or click **Browse** to choose one. Downloads already in the list stay where they are; new ones go to the new folder.

![Options, Save to: the category's folder and its Browse button](images/help/saveto-folder.webp)
*Type the folder or click Browse.*

## Keep every category's folder inside one folder {#general-folder}

General's folder holds the folder of every category that has no folder of its own. Change General's folder, and those categories move inside it, each in a folder of its own name. For example, with General's folder set to `D:\Downloads`, videos go to `D:\Downloads\Video`, music to `D:\Downloads\Music` and archives to `D:\Downloads\Compressed`; a category of your own without a folder goes to `D:\Downloads\<its name>`.

1. Choose **General** under **Category**.
2. Type the folder under **Default download directory for "General" category**, or click **Browse**.
3. Click **OK**.

A category with a folder of its own keeps it: one you typed for it here, or one you picked for its downloads in **Download File Info** with **Remember this path for "…" category** ticked ([below](#change-folder-on-last)). Choose each category to see its folder, and type the one you want where it isn't inside General's. The steps, and when MDM makes the folders: [Keep every category's folder inside one folder](guide-change-download-folder.md#one-parent-folder).

This is not **Save every download in "General" category's folder** ([below](#one-folder)), which puts every download straight into General's folder, with no folder per category.

## Remember the last folder I chose {#change-folder-on-last}

**Change folder for "…" category on last selected**: when you pick another folder in **Download File Info**, it becomes the category's folder from then on. On by default, and each category has its own: choose the category under **Category**, then tick or untick it. It sets the first state of **Remember this path for "…" category** in that window, where you can still untick it for one download. Starting a download in the folder the category has already changes nothing: a category that follows General's folder goes on following it.

## Save every download in one folder {#one-folder}

**Save every download in "General" category's folder** sends every new download to General's folder, whatever its category: from the browser, **Add URL**, **Batch download**, Link grabber, queues, the command line, videos and torrents alike. Off by default. The categories still sort the list. For example, a video and a ZIP both go to `D:\Downloads`, with no `Video` or `Compressed` folder inside it. To keep a folder per category inside General's instead, leave this off ([above](#general-folder)).

1. Choose **General** under **Category**.
2. Set its folder under **Default download directory**.
3. Tick **Save every download in "General" category's folder** and click **OK**.

Meanwhile another category's **Default download directory** box shows General's folder, greyed, and its **Browse** is greyed: only General's folder can change. Each category keeps its own folder for when it is off again. A single download can still go elsewhere: change its folder in the window that starts it (**Remember this path** then changes General's folder). Downloads already in the list stay where they are.

![Options, Save to: Save every download in General's folder](images/help/saveto-one-folder.webp)
*One folder for every download, whatever its category.*

## Keep the server's date on finished files {#creation-date}

**Set file creation date as provided by the server** gives finished files the date the server reports for them, not the date you downloaded them. Off by default. Tick it to sort a folder by when files were published.

## Mark downloads as coming from the internet {#mark-of-the-web}

**Mark downloaded files as coming from the internet** is on by default. Every file MDM downloads (from the browser, a link you add, a video, a gallery, a torrent, and the files extracted from an archive) carries the mark a browser's downloads carry:

- On Windows, the Mark of the Web: SmartScreen checks a program before it first runs, and Office opens a document in Protected View.
- On a Mac, the quarantine attribute Gatekeeper checks.
- On Linux, where the file came from, which file managers show.

Unticked, no download is marked. On Windows, MDM also follows the Group Policy **Do not preserve zone information in file attachments**, as browsers do: when it is on (for the computer or for you), no download is marked, whatever this box says. Keep it on unless another tool of yours needs unmarked files.

## Temporary directory (not used) {#temporary-directory}

**Temporary directory** says **Not used: file parts are written next to the file**. MDM writes every connection straight into the final file (a part file next to it), so there is no temporary folder to set and nothing to put together when a download finishes. A download needs room only on the drive it is saved to.

## Next

- [Options: Downloads →](options-downloads.md)
- [All the Options pages](options.md)
