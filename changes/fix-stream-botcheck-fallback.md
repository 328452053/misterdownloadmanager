### Fixed

- **Videos behind a site's bot check download again** ([#3370](https://github.com/anefzaoui/misterdownloadmanager/issues/3370)):
  since 0.6.0 such a video failed at once with "the playlist: the server answered 403
  Forbidden". A playlist or first pieces the site refuses to MDM's own connection are now asked
  again the way a browser connects; refused that way too (or with no such connection, as on
  Windows 7), yt-dlp downloads the video itself, as it did before 0.6.0, and the download's log
  says why. A look-up the site's bot check refuses is
  made once more as yt-dlp suggests, impersonating a browser.
