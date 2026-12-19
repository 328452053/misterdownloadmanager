### Fixed

- **Downloads you paused stay paused when you add more** ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)):
  starting a playlist, Batch download's links or Link grabber's links resumed every download
  paused by hand in the same queue first, and the new ones waited behind them. Now only the new
  ones start; a queue's own Start still starts everything in it.
