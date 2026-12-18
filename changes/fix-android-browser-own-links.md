### Fixed

- **Android browser: an "open in app" link MDM itself would take stays in the browser**
  ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)): a file's address
  a page handed to apps reached MDM as if another app had shared it, without the page's
  cookies or the tab's private mode, and left the browser for the downloads list. It now opens
  in the tab like any link, so the file goes through the browser's own download and you come
  back to the page.
