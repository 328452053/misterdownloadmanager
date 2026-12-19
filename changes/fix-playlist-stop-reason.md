### Fixed

- **Download video: a playlist that lists only part of its videos says why**
  ([#2731](https://github.com/anefzaoui/misterdownloadmanager/issues/2731)): when yt-dlp gave up
  on the site's next page without an error (YouTube's "Incomplete data received. Giving up after
  3 retries"), the list stopped short of the size the site gives with nothing said, and List the
  rest came back the same. The window now says after how many videos it stopped and shows yt-dlp's
  warning, and List the rest stays offered; `playlist-info` prints the warning too.
