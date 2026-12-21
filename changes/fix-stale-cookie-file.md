### Fixed

- **A killed video look-up no longer makes later ones fail with "file exists"**: a run that was
  killed left its private cookie file behind, and a later process that got the same process id
  could not create its own. The old file is removed first.
