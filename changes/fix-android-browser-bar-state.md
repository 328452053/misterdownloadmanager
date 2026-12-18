### Fixed

- **Android browser: the shield's count and the address follow the page** ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)):
  on a site that moves to its next page without loading one, the shield counted on from the
  page before and the address bar kept the old address; a fast page's first requests could be
  left out of its count, or the last ones of the page before counted in; after Close private
  tabs the address bar was empty over the page shown.
