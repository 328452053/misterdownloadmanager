### Fixed

- **Videos: a stream whose key comes compressed downloads again**
  ([#3430](https://github.com/anefzaoui/misterdownloadmanager/issues/3430)): an encrypted HLS
  stream whose server sent its key compressed (gzip or deflate) stopped with "the key is 36
  bytes, not 16". The key, and a playlist or pieces sent the same way, are now uncompressed
  first, as browsers and yt-dlp do.
