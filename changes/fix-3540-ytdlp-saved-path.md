### Fixed

- **A video stuck at 99.9 % with "yt-dlp said it saved the file, but it isn't there"**
  ([#3540](https://github.com/anefzaoui/misterdownloadmanager/issues/3540)): when yt-dlp couldn't
  start the ffmpeg it was given (a library it needs missing or blocked, for example by a security
  program), it left the picture and the sound in two files and MDM looked for a joined file that
  was never made, the same on every retry. The download now says that ffmpeg couldn't be used and
  why, keeps both files for Resume to join once ffmpeg works again, and Delete with files removes
  them. An ffmpeg picked in Helpers under another name than `ffmpeg` is now found by yt-dlp too.
