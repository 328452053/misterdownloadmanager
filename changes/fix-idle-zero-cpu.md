### Fixed

- **An idle MDM in the notification area lets the computer rest** ([#2729](https://github.com/anefzaoui/misterdownloadmanager/issues/2729), [#2735](https://github.com/anefzaoui/misterdownloadmanager/issues/2735)):
  hidden with nothing downloading, MDM looked at its clock twice a second, and its crash monitor
  (the second process) woke about a hundred times a second. Now the clock looks every 10 seconds
  (sooner for a queue's start time), the freeze watchdog waits for the next frame, and the crash
  monitor waits for the app instead of looking.
