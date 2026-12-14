### Fixed

- **HLS pieces that hold no media** ([#3146](https://github.com/anefzaoui/misterdownloadmanager/issues/3146)):
  a piece answered with only a picture (or with nothing at all) is asked again, a picture in
  front of a piece is taken off, and a piece that stays empty fails the download instead of
  leaving a file silently shorter than the stream.
