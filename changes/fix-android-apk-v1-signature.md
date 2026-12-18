### Fixed

- **Android: the APKs carry a v1 (JAR) signature as well**: some phones refused to install MDM
  with "parsing failed, there is no signature files", because their install check looks only for
  the oldest kind of signature. The APKs are now signed with v1, v2 and v3, and the release check
  makes sure all three are there.
