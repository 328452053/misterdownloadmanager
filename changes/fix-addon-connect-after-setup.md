### Fixed

- **Browser integration on PCs whose registry tools are turned off** ([#2730](https://github.com/anefzaoui/misterdownloadmanager/issues/2730), [#2731](https://github.com/anefzaoui/misterdownloadmanager/issues/2731)):
  on Windows, where a policy turns off the registry editing tools (an organization's or a
  school's PCs, some tuned copies of Windows) or security software stops them, setup and
  **Set it up** left browser integration unset ("Registry editing has been disabled by your
  administrator"), so the add-on couldn't reach MDM. MDM now writes its browser entries itself.
