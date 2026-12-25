### Fixed

- **Windows: MDM can start itself again however it was started**
  ([#2733](https://github.com/anefzaoui/misterdownloadmanager/issues/2733)): when the program that
  started MDM gave it standard handles that are no longer open, starting MDM again (after a graphics
  failure, a crash or an update), its crash reports, the browser and Windows' own settings windows
  failed with "The handle is invalid", mostly unseen. They no longer depend on those handles, and
  the log says why a start fails.
