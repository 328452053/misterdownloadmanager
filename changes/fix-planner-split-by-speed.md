### Fixed

- **A free connection helps the part that would finish last**: it used to split the part with the
  most bytes left in half, whatever the speeds. It now picks the part that would finish last and
  takes a share that matches the two connections' speeds, so both end together and the end of a
  download waits less for a slow connection.
