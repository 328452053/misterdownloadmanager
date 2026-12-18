### Fixed

- **Video helpers: MDM uses its own yt-dlp, ffmpeg and gallery-dl, not whatever it finds on the
  computer** ([#2731](https://github.com/anefzaoui/misterdownloadmanager/issues/2731)): a copy on
  the `PATH` (an old pip install, say) was used in place of MDM's own, and a yt-dlp that old made
  every video look-up fail ("no such option: --no-exec"). Wherever MDM has a copy of its own for
  the system, it now offers and keeps that one; a program you pick with **Use another program...**
  is still used, and the system's only where MDM has none.
