### Fixed

- **Android and Linux: a video look-up isn't stopped while it still works**
  ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)): on a slow phone or
  connection, "yt-dlp took too long and was stopped" came after 90 seconds even while yt-dlp was
  still reading the page. It now gets up to 4 minutes as long as it keeps working, and still
  stops after 90 seconds when nothing happens any more.
