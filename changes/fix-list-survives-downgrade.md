### Fixed

- **Going back to an older MDM and then forward again no longer loses your download list**
  ([#3043](https://github.com/anefzaoui/misterdownloadmanager/issues/3043)): MDM 0.5.2 can't read
  a list 0.6 saved with something it doesn't know (a TorBox or Mega-Debrid account), put it aside
  and started an empty one, and 0.6 then kept that empty list. Now MDM keeps a copy of its list
  that older versions never touch, and when it starts after one that couldn't read the list, it
  brings the list back, settings included, with the downloads added meanwhile. The downloads of a
  list 0.6.0 saved come back too, from the copy 0.5.2 put aside. The older version still removes
  the passwords and keys its own list doesn't name from the keychain, so those may need typing
  again.
