### Fixed

- **Chinese: the extension's "Take downloads from this browser" switch no longer reads backwards**
  ([#3305](https://github.com/anefzaoui/misterdownloadmanager/issues/3305)): the Simplified
  (`从此浏览器接管下载任务`) and Traditional (`從此瀏覽器接管下載`) texts began with `从此`/`從此`,
  which Chinese also reads as the adverb "from now on", so `从此` + 「浏览器接管下载任务」 parsed as
  "from now on the browser takes the downloads" — the opposite of the switch. They now read
  `接管此浏览器的下载任务` and `接管此瀏覽器的下載`.
