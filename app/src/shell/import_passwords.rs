//! Imports other Chromium browsers' saved passwords into Arbalete's password manager (decision
//! 0015): read with each browser's key on the import's thread, added by the password manager's
//! own page, without a window, in the profile each went into.

use super::*;
use arbalete_core::import::passwords::Password;
use arbalete_core::import::secrets;

/// The passwords of each chosen browser profile, or why they could not be read.
pub(super) type Found = secrets::Passwords;

/// The page that adds them: Chromium's password manager, whose `passwordsPrivate` API stores a
/// password as its "Add password" does.
const PAGE: &str = "chrome://password-manager/passwords";

/// The page's title once every password is added, followed by how many were.
const DONE: &str = "arbalete-passwords-added:";

/// Adds the passwords read to the profiles they went into, but those a profile already has for
/// the same site and user name, the newer ones. Returns how many were read, and a line for each
/// browser profile whose passwords could not be.
pub(super) fn write(targets: &[(Choice, ProfileId)], mut found: Found) -> (usize, Vec<String>) {
    let (mut count, mut errors) = (0, Vec::new());
    for (choice, profile) in targets {
        match found.remove(&(choice.browser, choice.profile)) {
            None => {}
            Some(Err(error)) => errors.push(error),
            Some(Ok(passwords)) if passwords.is_empty() => {}
            Some(Ok(passwords)) => {
                count += passwords.len();
                if !add(*profile, &passwords) {
                    errors.push("Some passwords were not imported".to_string());
                }
            }
        }
    }
    (count, errors)
}

/// Opens the profile's password manager without a window, to add the passwords once it loads:
/// once the profile's web data is ready, which CEF waits for.
fn add(profile: ProfileId, passwords: &[Password]) -> bool {
    let id = NEXT_IMPORT.get();
    NEXT_IMPORT.set(id + 1);
    SCRIPTS.with_borrow_mut(|scripts| scripts.insert(id, script(passwords)));
    let kind = engine::PageKind::Passwords(id);
    engine::open_hidden_page(PAGE, kind, profile_context(profile).as_ref())
}

thread_local! {
    /// The scripts adding the passwords, by import, until the password manager runs them.
    static SCRIPTS: RefCell<HashMap<u32, String>> = RefCell::default();
    static NEXT_IMPORT: Cell<u32> = const { Cell::new(0) };
}

/// Adds the passwords one after the other, then tells how many were in its title: the password
/// manager turns down one it has for the same site and user name.
fn script(passwords: &[Password]) -> String {
    let list: Vec<_> = passwords
        .iter()
        .map(|p| json!({ "url": p.url, "username": p.username, "password": p.password }))
        .collect();
    let list = serde_json::Value::from(list);
    format!(
        "(async () => {{
          let added = 0;
          try {{
            for (const p of {list}) {{
              const password = {{ ...p, note: '', useAccountStore: false }};
              await chrome.passwordsPrivate.addPassword(password).then(() => added++, () => {{}});
            }}
          }} finally {{
            document.title = '{DONE}' + added;
          }}
        }})()"
    )
}

/// The password manager has loaded: it adds the passwords of the import `id`, once.
pub(crate) fn passwords_loaded(id: u32, browser: Page, url: &str) {
    if !url.starts_with(PAGE) {
        return;
    }
    if let Some(script) = SCRIPTS.with_borrow_mut(|scripts| scripts.remove(&id)) {
        browser.run_script(&script);
    }
}

/// The passwords are added: the page closes.
pub(crate) fn passwords_title(browser: Page, title: &str) {
    let Some(added) = title.strip_prefix(DONE) else {
        return;
    };
    eprintln!("{added} passwords imported");
    // Not while the engine tells of the title.
    engine::post(move || browser.close(true));
}
