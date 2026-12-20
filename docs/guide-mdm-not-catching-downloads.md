# Why doesn't MDM catch my downloads?

[← Back to docs index](README.md)

Usually the browser add-on isn't installed or turned on, the file's type isn't on MDM's list, or the site is on the list MDM leaves to the browser. Click MDM's button on the browser's toolbar: a red **!** there means the browser can't reach MDM, and the popup says why. Any link can still go to MDM: right-click it and choose **Download with Mister Download Manager**.

## Check these, in order

1. **Is the add-on installed and turned on?** Look for **Mister Download Manager** on the browser's extensions page. If it isn't there, see [Catch downloads from your browser](guide-catch-browser-downloads.md).
2. **Does its button show a red !?** Then the browser can't reach MDM. Click the button: the popup says why, and **How to fix it** opens the answer for that reason ([The browser and MDM aren't connected](browser-help.md)).
3. **Is taking downloads paused?** **II** on the add-on's button means it is paused, everywhere or on that site. In the popup, turn **Pause on** off, or **Settings → Take downloads from this browser** on.
4. **Is browser integration on in MDM?** In **Options → General**, **Use advanced browser integration** must be ticked, and your browser ticked under **Capture downloads from the following browsers**.
5. **Is the file's type on the list?** MDM takes only the types listed in **Options → File types → Automatically start downloading the following file types**. Add the type (for example `EPUB`), or put a single `*` there to take every file that has an extension.
6. **Is the site left to the browser?** Look in **Options → File types → Don't start downloading automatically from the following sites**, and on the add-on popup's **This page** tab (**Never take downloads from**).
7. **May the add-on read this site, and run in this window?** In Firefox, **Access your data for all websites** must be on, and a private window needs **Run in Private Windows**; in Chrome, Edge and Brave, **Site access** must be **On all sites**, and an Incognito window needs **Allow in Incognito**. See [Let the extension work on every site and in private windows](guide-browser-extension-permissions.md).
8. **On Windows, was MDM installed with the setup?** A portable copy can't take downloads from the browser. Run the setup, with **Set up browser integration (Chrome, Edge, Brave, Firefox)** ticked.

![Options, General, with Use advanced browser integration and the list of browsers ringed](images/help/howto-notcatching-general.webp)
*Use advanced browser integration must be ticked, and your browser too.*

When none of this helps, the browser keeps the download, so nothing is lost.

## A PDF, a song or a video opens in the browser

The browser shows these itself. MDM takes them when their type is on the list and **Also take files the browser would open** is ticked in **Options → General → Keys...**. That needs Chrome, Edge, Brave, Opera or Vivaldi version 128 or later, or Firefox. A page with a PDF viewer of its own keeps its file: open the file's address in a tab of its own.

## A Download video button is missing

The button over videos follows the same switches as the downloads, and it can be hidden for a site: see [How do I hide the Download video button?](guide-hide-video-button.md), which also says how to show it again.

## Next steps

- [The browser and MDM aren't connected: every reason →](browser-help.md)
- [How do I stop MDM from catching downloads from a site? →](guide-stop-catching-downloads.md)
- [Browser integration in detail →](browser-integration.md)
- [All how-to guides →](how-to.md)
