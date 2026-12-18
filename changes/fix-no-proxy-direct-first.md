### Fixed

- **"No proxy/socks" connects directly again**
  ([discussion #3214](https://github.com/anefzaoui/misterdownloadmanager/discussions/3214),
  [#2730](https://github.com/anefzaoui/misterdownloadmanager/issues/2730)): with "Use
  proxy/socks from a browser's request if there are download errors" ticked (the default),
  downloads went through Windows' proxy at once. Now the direct connection always comes first,
  and only a server that gives no answer directly (its name not found, the connection refused,
  cut or not answered in time) is tried again through the system's proxy. The same goes for
  MDM's own downloads, its update check, and video pages and galleries (yt-dlp, gallery-dl). If
  you reach some sites only through a proxy program's system proxy (Clash, v2rayN and similar),
  their downloads now try directly first, then go through it; choose **Use system settings** to
  go through it at once.
