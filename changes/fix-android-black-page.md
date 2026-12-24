### Fixed

- **Android: a page that stays black is drawn another way** ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)):
  on some phones the built-in browser loads a page and shows only black. MDM now notices this and
  draws the page without the phone's graphics chip, and keeps doing so if that helped. **Browser
  settings** has a switch for it, **Draw pages without the graphics chip**: pages are slower that
  way, and videos inside a page show only in full screen. It wasn't tried on a phone that has the
  fault, so it may not help on every one: if your pages still stay black, say so in #2736.
