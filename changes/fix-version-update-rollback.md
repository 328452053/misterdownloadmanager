### Fixed

- **Release preparation** restores the original `Cargo.toml` if Cargo fails to update the lock file. An edit made while Cargo was running is kept and the command warns about it.
