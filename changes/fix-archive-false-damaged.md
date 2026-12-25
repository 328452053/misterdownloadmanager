### Fixed

- **A good archive is no longer called damaged** ([#3448](https://github.com/anefzaoui/misterdownloadmanager/issues/3448)): a ZIP whose files all read
  back whole says so, also when 7-Zip complains about its headers, as it does with the ZIPs some
  sites make; and an archive another program is still using when MDM tests or extracts it is said
  to be in use, not **Damaged**, with no offer to download it again.
