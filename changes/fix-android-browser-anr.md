### Fixed

- **Android: Browser settings open without loading a page** ([#3532](https://github.com/anefzaoui/misterdownloadmanager/issues/3532)):
  opened from Settings → Browser (search engine, home page, clear browsing data), the browser's
  settings loaded its home page under them, so they froze wherever the browser's page did, with
  ad blocking on or off. They now open alone, and Back returns to Settings. (Clearing the data
  itself still starts the browser's engine, so on those phones it can still pause after you confirm.)
