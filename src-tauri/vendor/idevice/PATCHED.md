# idevice 0.1.68, patched for iDeviceX

This is the `idevice` crate 0.1.68 from crates.io (MIT licence, https://github.com/jkcoxson/idevice).

One change, in `src/services/mobilebackup2.rs`:

- `BackupDelegate::on_file_error(path, code, message)` is new. During a backup, the device sends an error message for each file it cannot read. Version 0.1.68 reads that message and drops it. The patch logs it and passes it to the delegate.

Remove this folder and the `[patch.crates-io]` entry in `Cargo.toml` when an idevice release reports these errors.
