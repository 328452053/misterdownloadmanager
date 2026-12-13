### Fixed

- **YouTube: a Look up that fails with "Requested format is not available" for want of a JavaScript runtime says so and offers Node.js** ([#3108](https://github.com/anefzaoui/misterdownloadmanager/issues/3108)): without a JavaScript runtime, yt-dlp drops YouTube's formats and the Look up failed with only yt-dlp's words, without saying why or offering the fix. Download video now shows the note that YouTube needs a JavaScript runtime, with **Install Node.js** (the page is looked up again once it is in), and the browser's video menu shows the same note under the error.
