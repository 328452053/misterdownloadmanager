### Fixed

- **"Why MDM can't connect" no longer opens at start when nothing is downloading**
  ([#3335](https://github.com/anefzaoui/misterdownloadmanager/issues/3335)): with no internet
  yet when MDM starts (a VPN still to connect), the failed update check opened it. A failure of
  MDM's own request now stays in its log, and the notice opens only when one of your downloads
  can't connect.
