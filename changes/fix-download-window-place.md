### Fixed

- **Download windows open where you last moved them** ([#2728](https://github.com/anefzaoui/misterdownloadmanager/issues/2728)):
  since 0.6.0 every progress window and Download complete window opened in the stack in the corner of
  the screen, even after you had moved the last one to the middle. Each kind of window now remembers
  where you last moved one and the next one opens there, kept inside the screen (a step further for
  each one already there), with the stack on or off, after a restart too. A kind you never moved
  still opens in the stack. Turning "Stack download windows" on or off in Options forgets those
  places, so one accidental drag doesn't stay for good.
