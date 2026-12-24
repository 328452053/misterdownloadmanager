### Fixed

- **Android 13 and older: the app no longer closes when a download is over in a moment**
  ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)): a small file could finish
  before Android had started the service that keeps downloads running, and stopping that service then
  made Android close the app.
