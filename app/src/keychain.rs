//! Reads keys in the user's keychains: Arbalete's own, and another browser's to import its cookies
//! and passwords. Shared by the CEF build (mac.rs) and the //chrome one.

use std::ffi::{CStr, c_char, c_void};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainFindGenericPassword(
        keychains: *const c_void,
        service_length: u32,
        service: *const c_char,
        account_length: u32,
        account: *const c_char,
        password_length: *mut u32,
        password: *mut *mut c_void,
        item: *mut *mut c_void,
    ) -> i32;
    fn SecKeychainItemFreeContent(attributes: *mut c_void, data: *mut c_void) -> i32;
}

/// Reads another Chromium browser's key, in the keychain item `service` whatever its account, to
/// import its cookies (decision 0012): macOS asks the user each time, as the item is that
/// browser's. `None` when there is none, an error when the user did not allow it.
pub fn read_browser_key(service: &str) -> Result<Option<Vec<u8>>, ()> {
    let service = std::ffi::CString::new(service).map_err(|_| ())?;
    read_key((&service, c""))
}

/// Reads a key in the user's keychains, asking the user when the app may not yet: `None` when
/// there is none, an error when it could not. An empty account matches any.
pub fn read_key((service, account): (&CStr, &CStr)) -> Result<Option<Vec<u8>>, ()> {
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    let mut length = 0;
    let mut password = std::ptr::null_mut();
    // SAFETY: the names are C strings of the lengths given, and the key, when read, is copied and
    // freed right away.
    unsafe {
        let status = SecKeychainFindGenericPassword(
            std::ptr::null(),
            service.count_bytes() as u32,
            service.as_ptr(),
            account.count_bytes() as u32,
            if account.is_empty() {
                std::ptr::null()
            } else {
                account.as_ptr()
            },
            &raw mut length,
            &raw mut password,
            std::ptr::null_mut(),
        );
        let key = (!password.is_null()).then(|| {
            let key = std::slice::from_raw_parts(password as *const u8, length as usize).to_vec();
            SecKeychainItemFreeContent(std::ptr::null_mut(), password);
            key
        });
        match status {
            0 => Ok(key),
            ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            _ => Err(()),
        }
    }
}
