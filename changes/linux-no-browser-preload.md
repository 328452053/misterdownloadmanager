### Fixed

- **Linux:** a video from the browser's button that MDM had to start no longer ends with "yt-dlp said it saved the file, but it isn't there". Vivaldi starts everything with its own copy of a video library preloaded (`LD_PRELOAD`), MDM inherited it, and the system ffmpeg crashed when joining the video and its sound. MDM now starts without the browser's preloaded libraries (#3212).
