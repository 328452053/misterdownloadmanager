### Fixed

- **"The file changed on the server" part way through a download from a CDN** ([#3486](https://github.com/anefzaoui/misterdownloadmanager/issues/3486), [#3535](https://github.com/anefzaoui/misterdownloadmanager/issues/3535)):
  a CDN whose servers each keep their own copy of a file, each under its own ETag and date, no
  longer stops the download at 50-80 % or on every Resume: MDM compares the other copy's bytes
  with its own at three places and goes on with both when they are the same. A copy whose bytes
  differ, or a file no server still has in the version being downloaded, still stops it.
