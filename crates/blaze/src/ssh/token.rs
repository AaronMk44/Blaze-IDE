//! A one-use token per SSH connection, so the saved password is given at most once.
//!
//! Blaze makes a named Windows event that starts "set" and resets itself when someone
//! takes it. The askpass helper takes it before handing out the password; a second
//! password question on the same connection finds it taken and asks in the terminal.

#[cfg(windows)]
pub use windows::{Token, take};

#[cfg(windows)]
mod windows {
    use std::io;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Held by Blaze for as long as the connection's terminal is kept.
    pub struct Token {
        name: String,
        handle: HANDLE,
    }

    impl Token {
        pub fn create() -> io::Result<Token> {
            let name = format!("Local\\Blaze-SSH-{}", uuid::Uuid::new_v4().simple());
            let wide_name = wide(&name);
            // Auto-reset (FALSE), starts set (TRUE): exactly one wait succeeds.
            // SAFETY: `wide_name` is NUL-terminated; default security.
            let handle = unsafe { CreateEventW(std::ptr::null(), 0, 1, wide_name.as_ptr()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Token { name, handle })
        }

        pub fn name(&self) -> &str {
            &self.name
        }
    }

    impl Drop for Token {
        fn drop(&mut self) {
            // SAFETY: our own handle, closed once.
            unsafe { CloseHandle(self.handle) };
        }
    }

    /// Take the token named `name`. True only for the first taker; false when it is
    /// gone or was never made.
    pub fn take(name: &str) -> bool {
        let wide_name = wide(name);
        // SAFETY: `wide_name` is NUL-terminated.
        let handle = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide_name.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        // SAFETY: a valid handle, closed right after.
        let taken = unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0;
        unsafe { CloseHandle(handle) };
        taken
    }
}

#[cfg(not(windows))]
pub use other::{Token, take};

#[cfg(not(windows))]
mod other {
    use std::io;

    /// Passwords aren't saved off Windows, so there is nothing to give out once.
    pub struct Token;

    impl Token {
        pub fn create() -> io::Result<Token> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn name(&self) -> &str {
            ""
        }
    }

    pub fn take(_name: &str) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn each_token_is_taken_once() {
        let a = Token::create().unwrap();
        let b = Token::create().unwrap();
        assert_ne!(a.name(), b.name());
        assert!(a.name().starts_with("Local\\Blaze-SSH-"), "{}", a.name());
        assert!(take(a.name()));
        assert!(!take(a.name()));
        assert!(take(b.name()));
        let c = Token::create().unwrap();
        let name = c.name().to_owned();
        drop(c);
        assert!(!take(&name));
        assert!(!take("Local\\Blaze-SSH-missing"));
    }
}
