### Fixed

- **YouTube: a Look up that fails on an outdated system yt-dlp says so and offers MDM's own copy**
  ([#2973](https://github.com/anefzaoui/misterdownloadmanager/issues/2973)): YouTube's
  `"The page needs to be reloaded"` error (returned to outdated yt-dlp releases with signed-in
  browser cookies) is now recognised as an out-of-date yt-dlp failure, so MDM's own copy updates
  automatically. When MDM ran a system-installed yt-dlp (which MDM never updates automatically)
  and a Look up fails with an outdated-yt-dlp error, **Download video** now explains why and offers
  **Use MDM's own copy** (looking the page up again once it is installed), and the browser's video
  menu shows the same note with its help link.
