//! Saved SSH passwords, in Windows Credential Manager under the user's Windows login.
//! Never in Blaze's config file. Not offered on macOS and Linux.

/// Whether passwords can be saved on this system.
pub const SUPPORTED: bool = cfg!(windows);

/// The credential's name for a server.
pub fn target(server_id: &str) -> String {
    format!("Blaze SSH/{server_id}")
}

/// Whether a password is saved under `target`. The password is dropped at once.
pub fn exists(target: &str) -> bool {
    matches!(read(target), Ok(Some(_)))
}

#[cfg(windows)]
pub use windows::{delete, read, save};

#[cfg(windows)]
mod windows {
    use std::io;

    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Save (or replace) the password. Stored as UTF-16, as Windows' own tools expect.
    pub fn save(target: &str, user: &str, password: &str) -> io::Result<()> {
        let mut name = wide(target);
        let mut user = wide(user);
        let mut blob: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: u32::try_from(blob.len()).map_err(io::Error::other)?,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: user.as_mut_ptr(),
            ..Default::default()
        };
        // SAFETY: every pointer points into a buffer that lives until after the call.
        let ok = unsafe { CredWriteW(&credential, 0) };
        blob.fill(0);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The saved password, if there is one.
    pub fn read(target: &str) -> io::Result<Option<String>> {
        let name = wide(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` is NUL-terminated; `found` receives a buffer freed below.
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            // SAFETY: no other call in between.
            return match unsafe { GetLastError() } {
                ERROR_NOT_FOUND => Ok(None),
                code => Err(io::Error::from_raw_os_error(code as i32)),
            };
        }
        // SAFETY: on success `found` is a valid credential until `CredFree`.
        let password = unsafe {
            let c = &*found;
            let bytes = if c.CredentialBlob.is_null() {
                &[][..]
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)
            };
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            String::from_utf16(&units)
        };
        // SAFETY: allocated by `CredReadW`.
        unsafe { CredFree(found.cast()) };
        password
            .map(Some)
            .map_err(|_| io::Error::other("the saved password isn't readable text"))
    }

    /// Remove the saved password. Nothing saved is fine.
    pub fn delete(target: &str) -> io::Result<()> {
        let name = wide(target);
        // SAFETY: `name` is NUL-terminated.
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            // SAFETY: no other call in between.
            let code = unsafe { GetLastError() };
            if code != ERROR_NOT_FOUND {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn save(_target: &str, _user: &str, _password: &str) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
pub fn read(_target: &str) -> std::io::Result<Option<String>> {
    Ok(None)
}

#[cfg(not(windows))]
pub fn delete(_target: &str) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_names_the_server() {
        assert_eq!(target("abc"), "Blaze SSH/abc");
    }

    /// Deletes the test credential however the test ends.
    #[cfg(windows)]
    struct Cleanup(String);

    #[cfg(windows)]
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = delete(&self.0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn credential_round_trip() {
        let t = Cleanup(format!("Blaze SSH test/{}", uuid::Uuid::new_v4()));
        let t = t.0.as_str();
        assert_eq!(read(t).unwrap(), None);
        assert!(!exists(t));
        let password = "pä55 \"wörd\" 'x' ✓";
        save(t, "deploy", password).unwrap();
        assert_eq!(read(t).unwrap().as_deref(), Some(password));
        assert!(exists(t));
        save(t, "deploy", "second").unwrap();
        assert_eq!(read(t).unwrap().as_deref(), Some("second"));
        delete(t).unwrap();
        assert_eq!(read(t).unwrap(), None);
        assert!(!exists(t));
        delete(t).unwrap();
    }
}
