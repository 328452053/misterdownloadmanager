### Changed

- **Android: the APKs carry a v1 (JAR) signature as well as v2 and v3**, for package installers
  that read only the oldest kind of signature. The release check makes sure all three are there.
