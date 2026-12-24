### Fixed

- **Windows: opening a window or a menu no longer waits for Windows Explorer** ([#2728](https://github.com/anefzaoui/misterdownloadmanager/issues/2728)):
  for each new window, MDM told the taskbar about its button and waited for the answer. While
  Explorer was busy or didn't answer, all of MDM's windows stood still. The taskbar is told beside
  the window now.
