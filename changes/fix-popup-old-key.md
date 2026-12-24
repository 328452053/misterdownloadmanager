### Fixed

- **Browser add-on: the popup names the key chosen last** ([#2741](https://github.com/anefzaoui/misterdownloadmanager/issues/2741)):
  after the key that leaves a download to the browser was changed in MDM's window, the add-on's
  popup could go on naming the old one for a while. It asks MDM each time it opens, and the add-on
  asks again after you were in another window.
