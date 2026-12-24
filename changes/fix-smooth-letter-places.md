### Fixed

- **Windows: smooth text has even spaces between its letters at 100 %**
  ([#2729](https://github.com/anefzaoui/misterdownloadmanager/issues/2729)): with View → Text →
  Smooth, letters were moved to whole pixels while their widths have fractions, so words such as
  "advanced" showed gaps. Each letter is now drawn where it belongs, to a quarter pixel.
