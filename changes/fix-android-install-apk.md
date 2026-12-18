### Fixed

- **Android: a downloaded .apk installs from MDM**
  ([#3248](https://github.com/anefzaoui/misterdownloadmanager/issues/3248)): Open hands it to
  Android's installer, which asks once to allow MDM under "Install unknown apps", instead of doing
  nothing. In the Google Play edition, which may not install apps, Open shows the file in its
  folder, where the Files app installs it.
