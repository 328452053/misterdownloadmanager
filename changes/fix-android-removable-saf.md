### Fixed

- **Android: downloads to an SD card or a USB drive**
  ([#3243](https://github.com/anefzaoui/misterdownloadmanager/issues/3243)): a download folder
  picked on a removable drive failed with "Permission denied" on Android 11 and later. MDM now
  writes there through the access you give the folder in the picker, and keeps that access after
  a restart. A file of the same name that is already there is never overwritten: the download
  gets a numbered name, as elsewhere. A folder picked on such a drive with an earlier version
  needs to be picked again once. Not yet in such a folder: video downloads (yt-dlp and ffmpeg),
  torrents, moving or renaming a finished download, and Repair; "Replace existing" saves a
  numbered copy there instead of replacing the file.
