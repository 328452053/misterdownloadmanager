### Fixed

- **Android: Helpers no longer offers Node.js, whose install could only fail**
  ([#3359](https://github.com/anefzaoui/misterdownloadmanager/issues/3359)): Node.js has no build
  for Android, and Android runs no program an app downloads; video pages run their JavaScript with
  the QuickJS the app carries.
