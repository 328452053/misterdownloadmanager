### Fixed

- **A TikTok or Facebook share link goes to Download video** ([#2736](https://github.com/anefzaoui/misterdownloadmanager/issues/2736)):
  the short links TikTok's Share gives (`vm.tiktok.com`, `vt.tiktok.com`, `tiktok.com/t/`) and
  Facebook's reel and video share links (`facebook.com/share/r/`, `share/v/`, also on
  `web.facebook.com`), pasted in Add a link or shared to MDM, are looked up as videos instead of
  being downloaded as a small page or failing with "400 Bad Request".
