//! The cookies and saved passwords of the chosen Chromium browser profiles, read with each
//! browser's key (decisions 0012 and 0015). The app reads the keys, in the user's keychain.

use super::Choice;
use super::browsers::Browser;
use super::cookies::{self, Cookie, Error};
use super::passwords::{self, Password};
use super::safe_storage::{self, Key};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Each chosen browser's key, by its index, or why it could not be had, for the profiles that
/// asked for their cookies or passwords: asked once per browser, as macOS shows its own dialog
/// for it. Slow: on the import's thread.
pub type Keys = HashMap<usize, Result<Key, &'static str>>;

/// The cookies of each chosen browser profile, by its browser's and its own index, or why they
/// could not be read, as the user reads it.
pub type Cookies = HashMap<(usize, usize), Result<Vec<Cookie>, String>>;

/// The passwords of each chosen browser profile, as the cookies.
pub type Passwords = HashMap<(usize, usize), Result<Vec<Password>, String>>;

/// Reads the keys of the chosen browsers whose profiles asked for cookies or passwords, with
/// `read`, which reads a keychain item by its service: `None` when there is none, an error when
/// the user did not allow it.
pub fn read_keys(
    browsers: &[Browser],
    choices: &[Choice],
    read: impl Fn(&str) -> Result<Option<Vec<u8>>, ()>,
) -> Keys {
    let mut keys = Keys::new();
    for choice in choices.iter().filter(|c| c.cookies || c.passwords) {
        let service = browsers
            .get(choice.browser)
            .and_then(|b| safe_storage::service(b.name));
        if let Some(service) = service {
            keys.entry(choice.browser)
                .or_insert_with(|| match read(service) {
                    Ok(Some(password)) => Ok(Key::new(&password)),
                    Ok(None) => Err("its key is not in the keychain"),
                    Err(()) => Err("its key was not allowed"),
                });
        }
    }
    keys
}

/// The browser profile, as the user reads it: its browser's name alone when it has one profile.
pub fn label(browser: &Browser, profile: usize) -> String {
    match browser.profiles.as_slice() {
        [_] => browser.name.to_string(),
        profiles => format!("{} {}", browser.name, profiles[profile].name),
    }
}

/// Reads the cookies of the chosen profiles that asked for them, with their browser's key.
pub fn read_cookies(browsers: &[Browser], choices: &[Choice], keys: &Keys) -> Cookies {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    // Microseconds since 1601, as Chromium keeps them.
    let now = now.as_micros() as i64 + 11_644_473_600_000_000;
    read(
        browsers,
        choices,
        keys,
        |c| c.cookies,
        "cookies",
        |path, key| cookies::read(path, key, now),
    )
}

/// Reads the passwords of the chosen profiles that asked for them, with their browser's key.
pub fn read_passwords(browsers: &[Browser], choices: &[Choice], keys: &Keys) -> Passwords {
    read(
        browsers,
        choices,
        keys,
        |c| c.passwords,
        "passwords",
        passwords::read,
    )
}

fn read<T>(
    browsers: &[Browser],
    choices: &[Choice],
    keys: &Keys,
    asked: impl Fn(&Choice) -> bool,
    what: &str,
    read: impl Fn(&std::path::Path, &Key) -> Result<Vec<T>, Error>,
) -> HashMap<(usize, usize), Result<Vec<T>, String>> {
    let found = choices.iter().filter(|choice| asked(choice));
    let found = found.filter_map(|choice| {
        let browser = browsers.get(choice.browser)?;
        let profile = browser.profiles.get(choice.profile)?;
        let key = keys.get(&choice.browser)?;
        let read = key.as_ref().map_err(|error| *error).and_then(|key| {
            read(&profile.path, key).map_err(|error| match error {
                Error::Key => "they could not be decrypted",
                Error::Io(_) | Error::Sqlite(_) => "they could not be read",
            })
        });
        let label = label(browser, choice.profile);
        let read = read.map_err(|why| format!("{label}’s {what} were not imported: {why}"));
        Some(((choice.browser, choice.profile), read))
    });
    found.collect()
}
