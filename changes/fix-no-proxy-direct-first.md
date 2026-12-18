### Fixed

- **"No proxy/socks" connects directly again**
  ([discussion #3214](https://github.com/anefzaoui/misterdownloadmanager/discussions/3214),
  [#2730](https://github.com/anefzaoui/misterdownloadmanager/issues/2730)): with "Use
  proxy/socks from a browser's request if there are download errors" ticked, choosing "No
  proxy/socks" still sent downloads through Windows' proxy at once. Now, when you choose it, the
  direct connection always comes first, and only a server that gives no answer directly (its
  name not found, the connection refused, cut or not answered in time) is tried again the way
  "Use system settings" goes, the system's automatic configuration script included. The same
  goes for MDM's own requests, and for video pages and galleries (yt-dlp, gallery-dl). A proxy
  setting you never changed now shows as "Use system settings", which is how it always worked:
  if you reach sites through Clash, v2rayN or a similar program's system proxy and never changed
  this setting, nothing changes for you.
