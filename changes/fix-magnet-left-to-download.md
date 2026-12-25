### Fixed

- **Magnet links: trackers are told that there is something left to download**
  ([#2732](https://github.com/anefzaoui/misterdownloadmanager/issues/2732)): while it waited for a
  link's details, MDM told trackers that it already had everything, and a tracker may then leave
  out the people who share the whole torrent. MDM may find them sooner now.
