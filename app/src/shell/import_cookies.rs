//! Imports other Chromium browsers' cookies, so that their sites stay signed in (decision 0012):
//! read with each browser's key on the import's thread, written through the cookie manager of
//! the profile each went into.

use super::*;
use arbalete_core::import::secrets;

/// The cookies of each chosen browser profile, or why they could not be read.
pub(super) type Found = secrets::Cookies;

/// Reads a browser's key in the user's keychain, by its service: macOS asks the user.
pub(super) fn browser_key(service: &str) -> Result<Option<Vec<u8>>, ()> {
    #[cfg(target_os = "macos")]
    return crate::keychain::read_browser_key(service);
    #[cfg(not(target_os = "macos"))]
    Err(())
}

/// Hands the cookies read to the profiles they went into, but those a profile already has, the
/// newer sign-in. Returns how many were read, and a line for each browser profile whose cookies
/// could not be.
pub(super) fn write(targets: &[(Choice, ProfileId)], mut found: Found) -> (usize, Vec<String>) {
    let (mut count, mut errors) = (0, Vec::new());
    for (choice, profile) in targets {
        match found.remove(&(choice.browser, choice.profile)) {
            None => {}
            Some(Err(error)) => errors.push(error),
            Some(Ok(cookies)) if cookies.is_empty() => {}
            Some(Ok(cookies)) => {
                let read = cookies.len();
                let added = profile_context(*profile)
                    .is_some_and(|context| engine::add_cookies(context, cookies));
                if !added {
                    errors.push("Some cookies were not imported".to_string());
                    continue;
                }
                count += read;
            }
        }
    }
    (count, errors)
}

/// Tells how the cookies and passwords went once the import assistant closes: the first browser
/// whose cookies or passwords were not imported, or how many were.
pub(super) fn tell(cookies: usize, passwords: usize, errors: &[String]) {
    let text = match (errors.first(), cookies, passwords) {
        (Some(error), _, _) => error.clone(),
        (None, 0, 0) => return,
        (None, cookies, 0) => format!("{cookies} cookies imported: you stay signed in"),
        (None, 0, passwords) => format!("{passwords} passwords imported"),
        (None, cookies, passwords) => {
            format!("{cookies} cookies and {passwords} passwords imported: you stay signed in")
        }
    };
    toast(json!({ "text": text, "icon": "key" }));
}
