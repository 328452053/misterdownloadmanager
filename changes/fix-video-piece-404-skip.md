### Fixed

- **A video with a piece gone from the site downloads, as yt-dlp downloads it** ([#3285](https://github.com/anefzaoui/misterdownloadmanager/issues/3285)):
  when one piece of an HLS or DASH video answered 404 for good, MDM asked for a new list of
  pieces and, when that failed too (a playlist whose link works only a few times), the whole
  download failed at that piece, again on every try. Such a piece is now skipped as yt-dlp skips
  it, and the download's log says which one; the video plays its full length with those few
  seconds missing. The first piece, or several gone one after another, still stop the download.
