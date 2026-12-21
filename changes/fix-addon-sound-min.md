### Fixed

- **Browser add-on: short sounds missing from Media on this page**
  ([#3572](https://github.com/anefzaoui/misterdownloadmanager/issues/3572)): the list showed a
  sound a page played only from 64 KB, whatever Options → File types → **Don't take files smaller
  than** said, so short sound effects were missing. It now follows that minimum, 0 included (at 0,
  a page's own click or chime sound may be listed too; a higher minimum hides it). While MDM can't
  be reached, it keeps 64 KB. The video button never offers such a short sound as a video's.
