### Fixed

- **Downloads started together no longer outgrow the free space** ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)):
  each download's space check counts what the downloads already under way on the same drive still
  need. A playlist's videos (or a queue's files) started together each saw the whole free space,
  so 4 GB of videos could start with 2 GB free; now the ones that can't fit stop at once with
  "not enough disk space".
