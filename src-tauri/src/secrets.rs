// Saves backup passwords in the system's password store (Keychain on macOS, Credential Manager
// on Windows, the Secret Service on Linux), only when the user ticks "Remember". One entry per
// device, keyed by its UDID. Nothing is written to iDeviceX's own folder.

const SERVICE: &str = "iDeviceX backup password";

/// What the password store is called on this system, for messages.
pub fn store_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Keychain"
    } else if cfg!(windows) {
        "Credential Manager"
    } else {
        "your password store"
    }
}

fn entry(udid: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &udid.trim().to_uppercase())
        .map_err(|e| format!("The {} cannot be used: {e}", store_name()))
}

/// Saves (or replaces) the backup password for a device.
pub fn save(udid: &str, password: &str) -> Result<(), String> {
    entry(udid)?
        .set_password(password)
        .map_err(|e| format!("Could not save the password in the {}: {e}", store_name()))
}

/// The saved backup password for a device, if there is one.
pub fn get(udid: &str) -> Option<String> {
    entry(udid).ok()?.get_password().ok()
}

/// Removes the saved password for a device. Having none is not an error.
pub fn forget(udid: &str) -> Result<(), String> {
    match entry(udid)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!(
            "Could not remove the password from the {}: {e}",
            store_name()
        )),
    }
}

#[cfg(test)]
mod tests {
    /// Writes, reads and removes a throwaway entry in the real password store.
    /// Ignored by default because it touches the system's store.
    #[test]
    #[ignore]
    fn round_trip_in_the_real_store() {
        let id = "IDEVICEX-TEST-0000";
        super::save(id, "sample-1").unwrap();
        assert_eq!(super::get(id).as_deref(), Some("sample-1"));
        super::save(id, "sample-2").unwrap();
        assert_eq!(super::get(id).as_deref(), Some("sample-2"));
        super::forget(id).unwrap();
        assert_eq!(super::get(id), None);
        super::forget(id).unwrap();
    }
}
