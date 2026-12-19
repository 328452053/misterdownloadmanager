### Fixed

- **"No proxy/socks" connects directly**
  ([discussion #3214](https://github.com/anefzaoui/misterdownloadmanager/discussions/3214),
  [#2730](https://github.com/anefzaoui/misterdownloadmanager/issues/2730)): with "Use proxy/socks
  from a browser's request if there are download errors" ticked, as it is by default, choosing No
  proxy/socks still sent downloads through the system's proxy. No proxy/socks now goes directly
  for everything: downloads, MDM's own requests (crash reports too), torrents' HTTP trackers, and video pages and galleries (yt-dlp,
  gallery-dl and the ffmpeg they start), never through the system's proxy or the
  `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` variables. The default is now **Use system
  settings**, which is how the old default behaved: updating switches a No proxy/socks that went
  through the system's proxy to Use system settings once (settings exported from an earlier version too), so nothing changes for you. If you want
  direct connections, choose No proxy/socks again.
