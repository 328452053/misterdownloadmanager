# How do I start downloads without the Download File Info window?

[← Back to docs index](README.md)

Open **Options**, go to the **Downloads** page and untick **Show start download dialog**. New downloads then start at once, into their category's folder. On the same page, **Edit...** next to **Customize "Download progress" dialog** stops the progress window from opening, and **Show download complete dialog** turns off the window at the end.

## Skip Download File Info

1. Open **Downloads → Options** (or **Options** on the toolbar) and go to the **Downloads** page.
2. Untick **Show start download dialog**.
3. Click **OK**.

A download from the browser or a link you copy now starts straight away. It is saved in the folder of its category (see [How do I change where MDM saves downloads?](guide-change-download-folder.md)).

To put new downloads in a queue instead of starting them, tick **Do not start downloading, only add files to the queue** on the same page.

![Options, Downloads, with Show start download dialog and Show download complete dialog ringed](images/help/howto-skip-dialogs.webp)
*1 untick to start downloads at once, 2 untick to finish without a window.*

## Why does a download start before I click Start Download? {#starts-before-start}

**Start downloading immediately while displaying "Download File Info" dialog**, on the same page, is on by default: as soon as **Download File Info** opens, the download is already under way into the folder it shows, so no time is lost while you choose. Its row in the list says **Downloading** meanwhile.

- **Start Download** lets it go on.
- **Cancel** stops it, deletes what it fetched and takes it off the list, even when it finished while the window was open.

To have nothing download until you click **Start Download**, untick that setting. For example, on a metered connection: untick it, and a link you clicked by mistake downloads nothing; **Cancel** just closes the window.

## Two windows open when a download starts {#two-windows}

The two are, one after the other:

1. **Download File Info**, where you choose the folder and click **Start Download**. Untick **Show start download dialog** to skip it, as [above](#skip-download-file-info).
2. The download's **progress window**, which opens when you click **Start Download**. Its title is the percentage and the file's name, such as **2% film.mkv**. Choose **Don't show** or **Show minimized** for it, as [below](#stop-the-progress-window-from-popping-up).

For example, untick **Show start download dialog** and choose **Don't show**: a link clicked in the browser then opens no window until it finishes, and the download only appears in the list.

## Stop the progress window from popping up

1. On the **Downloads** page, click **Edit...** next to **Customize "Download progress" dialog**.
2. Under **Show download progress dialog when a download starts**, choose:
   - **Show minimized**: the progress window starts minimized on the taskbar and doesn't take the focus from the program you are in;
   - or **Don't show**: no progress window at all. The download goes on in the main window's list, where a double-click opens its progress window.
3. Click **OK**, and **OK** in Options.

![The Download progress dialog window with Don't show ringed](images/help/howto-skip-progress.webp)
*Show minimized keeps it on the taskbar; Don't show leaves the download in the list only.*

**Show normally** brings the window back.

## The progress window's Minimize hides it instead of putting it on the taskbar {#progress-on-taskbar}

**Minimize to the notification area** (**Options → General**, on by default) makes Minimize hide MDM's windows, a download's progress window too, next to the clock; the download goes on. To see it again, open MDM's main window from its icon there and double-click the download. Untick the setting to have Minimize leave the progress window on the taskbar like any other window. See [Why doesn't MDM close when I click X?](guide-close-or-keep-running.md)

## Turn off the Download complete window {#download-complete}

Untick **Show download complete dialog** on the **Downloads** page and click **OK**. A finished download then only changes its status in the list.

Downloads added together, such as a playlist, a batch or the links you start from **Link grabber** (the browser's **Download all links** too), open no **Download complete** each: one **Downloads complete** window comes when all of them are done, saying how many finished and listing those that failed, with **Open folder** and **Show in list**. Downloads you add one by one each show their own **Download complete**, also when a queue starts them. For example, three links started together from Link grabber end with one **Downloads complete**; the same three added one after the other end with three **Download complete** windows.

To see fewer of them:

- **Snooze**, in either window, keeps them away **For 30 minutes**, **For 1 hour**, **For 8 hours** or **Until MDM restarts**. The **Downloads** page says until when, with **Resume now**.
- **Don't show this dialog again**, ticked before you close either window, unticks **Show download complete dialog** for you, for every download. Tick the setting again to have them back.

## Keep the windows from interrupting a game or a film

**Don't show pop-ups while a full-screen app or presentation is running**, on the same page and on by default, makes **Download complete** and the other windows MDM opens by itself wait while a full-screen game, video or presentation is on. They show when you are back, one after the other.

## Next steps

- [Every setting on the Downloads page →](options.md#downloads)
- [How do I stop MDM from catching downloads from a site? →](guide-stop-catching-downloads.md)
- [How do I download one file at a time? →](guide-one-download-at-a-time.md)
- [All how-to guides →](how-to.md)
