### Fixed

- **Finished torrents no longer download their deleted files again by themselves** ([#2732](https://github.com/anefzaoui/misterdownloadmanager/issues/2732)):
  with **Keep sharing torrents after they finish** on, a finished torrent whose files were deleted
  made them again when MDM started and downloaded them out of sight, while its row still said
  Complete, so **Stop** had nothing to stop. Now such a torrent isn't shared (**Recheck** shows
  what is missing, and **Resume** then downloads it); one that finds pieces missing while it is
  shared stops and says so in its event log, and **Resume** downloads them again.
