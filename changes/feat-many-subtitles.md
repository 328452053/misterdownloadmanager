### Added

- **The subtitles of many videos at once**
  ([#2731](https://github.com/anefzaoui/misterdownloadmanager/issues/2731), found by the maintainer
  while saving those of a few hundred videos): **Subtitles only** is now there for a whole
  playlist, in the window and as `playlist-get -f "subs:"`, and `video-get --from-file` takes a
  text file of addresses. One video that fails or has no subtitles doesn't stop the rest; the end
  says how many worked, and which didn't and why; started again, the command skips what it saved.
  Each video's own language can be chosen (`--subs original`), never a dub's or a translation.
  `--name-template` puts a video's id in its file name. A video the site refuses is set aside;
  when it refuses several in a row, MDM waits, at least as long as the site asks for, and says so. YouTube's
  automatic subtitles no longer overlap in the SRT files MDM saves: a line ends when the next one
  begins.
