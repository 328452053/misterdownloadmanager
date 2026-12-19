### Fixed

- **No freeze when Download complete opens while the graphics card is busy** ([#3345](https://github.com/anefzaoui/misterdownloadmanager/issues/3345)):
  a new window (Download complete, a download's progress window, a dialog) waited for the graphics card to finish everything MDM had sent it, and a card held up by its driver or another program froze MDM's window for seconds. The window now opens once the card is done, and MDM's window keeps answering meanwhile.
