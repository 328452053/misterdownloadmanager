### Fixed

- **The log no longer fills with the FTP library's "transfer stream dropped" notice**: every
  stopped part of an FTP download wrote it at warning level, drowning the lines that matter.
  The FTP library now logs errors only.
