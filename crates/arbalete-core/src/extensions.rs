//! The extensions installed in a Chromium profile, read from its `Secure Preferences` and their
//! manifests: what Arbalete's buttons show, and what an import offers (decision 0008).

use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// An extension the user installed in a profile, as its button shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    /// Its button's popup, a path in the extension, if it has one.
    #[serde(skip)]
    pub popup: Option<String>,
    /// Its button's icon file.
    #[serde(skip)]
    pub icon: Option<PathBuf>,
    /// Its options page, a path in the extension, if it has one.
    #[serde(skip)]
    pub options: Option<String>,
    /// Its options page opens in a tab rather than a window: its manifest asks for it, or it
    /// predates `options_ui`.
    #[serde(skip)]
    pub options_in_tab: bool,
    /// Turned off by the user (or by Chromium), it stays installed but does not run.
    pub enabled: bool,
    /// Allowed in incognito by the user, on Chromium's page of the extension, like Chrome's: it
    /// runs in the profile's incognito windows too.
    #[serde(skip)]
    pub incognito: bool,
    pub description: String,
    pub version: String,
    /// What the library details, like Chromium's extensions page.
    #[serde(skip)]
    pub details: Details,
}

/// An extension's details, from its manifest and from Chromium's preferences.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// The browser APIs it asks for, like `storage` or `tabs`.
    pub permissions: Vec<String>,
    /// The sites it may read and change, like `<all_urls>`.
    pub sites: Vec<String>,
    /// Those of its sites its permissions grant, which its content scripts' do not count in.
    pub hosts: Vec<String>,
    pub homepage: Option<String>,
    pub manifest_version: u64,
    /// Installed from the Chrome Web Store.
    pub from_store: bool,
    /// Installed by the browser itself, or by the computer's maker, not by the user.
    pub by_default: bool,
    /// Loaded from a folder of the user's, in developer mode: its path.
    pub unpacked: Option<PathBuf>,
    /// When it was installed and last updated, in milliseconds since the Unix epoch.
    pub installed_at: Option<u64>,
    pub updated_at: Option<u64>,
}

/// A time Chromium's preferences hold, in microseconds since 1601 as text, in milliseconds since
/// the Unix epoch.
fn preference_time(value: &Value) -> Option<u64> {
    const UNIX_EPOCH_SINCE_1601_MICROS: u64 = 11_644_473_600_000_000;
    let micros: u64 = value.as_str()?.parse().ok()?;
    Some(micros.checked_sub(UNIX_EPOCH_SINCE_1601_MICROS)? / 1000)
}

/// Where Chromium installs extensions, as its preferences record it: from the Web Store or
/// elsewhere into the profile (1), unpacked by the user (4), or by other programs (6, 7). Its own
/// components (5) and extensions loaded from the command line (8) are not the user's.
const USER_LOCATIONS: [i64; 4] = [1, 4, 6, 7];

/// The extensions installed in a profile's directory, enabled or not, by name.
pub fn installed(profile_dir: &Path) -> Vec<Installed> {
    let preferences = std::fs::read(profile_dir.join("Secure Preferences")).ok();
    let preferences: Value = preferences
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let Some(settings) = preferences["extensions"]["settings"].as_object() else {
        return Vec::new();
    };
    let mut list: Vec<_> = settings
        .iter()
        .filter(|(_, setting)| {
            let location = setting["location"].as_i64().unwrap_or_default();
            USER_LOCATIONS.contains(&location)
        })
        .filter_map(|(id, setting)| {
            let path = Path::new(setting["path"].as_str()?);
            let dir = if path.is_absolute() {
                path.to_path_buf()
            } else {
                profile_dir.join("Extensions").join(path)
            };
            let disabled = setting["disable_reasons"]
                .as_array()
                .is_some_and(|reasons| !reasons.is_empty());
            let extension = read_manifest(id, &dir)?;
            let details = Details {
                from_store: setting["from_webstore"].as_bool().unwrap_or_default(),
                by_default: setting["was_installed_by_default"] == true
                    || setting["was_installed_by_oem"] == true,
                unpacked: (setting["location"] == 4).then(|| dir.clone()),
                installed_at: preference_time(&setting["first_install_time"]),
                updated_at: preference_time(&setting["last_update_time"]),
                ..extension.details
            };
            Some(Installed {
                enabled: !disabled,
                incognito: setting["incognito"] == true,
                details,
                ..extension
            })
        })
        .collect();
    list.sort_by_key(|extension| extension.name.to_lowercase());
    list
}

/// The extensions of another Chromium browser's profile, in its directory, that an import brings
/// along, like Arc's: those the user installed from the Chrome Web Store, which installs them in
/// Arbalete again. The browser's own, and those from elsewhere, are left.
pub fn importable(profile_dir: &Path) -> Vec<Installed> {
    let mut list = installed(profile_dir);
    list.retain(|extension| extension.details.from_store && !extension.details.by_default);
    list
}

/// An extension's name, popup and icon, from its manifest in `dir`.
pub fn read_manifest(id: &str, dir: &Path) -> Option<Installed> {
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).ok()?).ok()?;
    // Manifest V2 extensions have a browser action instead.
    let action = if manifest["action"].is_object() {
        &manifest["action"]
    } else {
        &manifest["browser_action"]
    };
    let icon = largest_icon(&action["default_icon"]).or_else(|| largest_icon(&manifest["icons"]));
    Some(Installed {
        id: id.to_string(),
        name: localized(dir, &manifest, manifest["name"].as_str()?),
        popup: action["default_popup"]
            .as_str()
            .filter(|popup| !popup.is_empty())
            .map(str::to_string),
        icon: icon.map(|icon| dir.join(icon.trim_start_matches('/'))),
        options: manifest["options_ui"]["page"]
            .as_str()
            .or(manifest["options_page"].as_str())
            .map(str::to_string),
        options_in_tab: manifest["options_ui"]["open_in_tab"] == true
            || manifest["options_ui"]["page"].is_null(),
        enabled: true,
        incognito: false,
        description: localized(
            dir,
            &manifest,
            manifest["description"].as_str().unwrap_or_default(),
        ),
        version: manifest["version"].as_str().unwrap_or_default().to_string(),
        details: manifest_details(&manifest),
    })
}

/// What an extension's manifest says it asks for: the browser APIs, and the sites its permissions
/// and content scripts reach, each once.
pub fn manifest_details(manifest: &Value) -> Details {
    let strings = |value: &Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    };
    let is_site = |entry: &String| entry.contains("://") || entry == "<all_urls>";
    // Manifest V2 lists the sites among its permissions.
    let (mut hosts, permissions): (Vec<_>, Vec<_>) = strings(&manifest["permissions"])
        .into_iter()
        .partition(is_site);
    hosts.extend(strings(&manifest["host_permissions"]));
    let mut sites = hosts.clone();
    let scripts = manifest["content_scripts"].as_array().into_iter().flatten();
    sites.extend(scripts.flat_map(|script| strings(&script["matches"])));
    let mut unique = Vec::new();
    for site in sites {
        if !unique.contains(&site) {
            unique.push(site);
        }
    }
    Details {
        permissions,
        sites: unique,
        hosts,
        homepage: manifest["homepage_url"].as_str().map(str::to_string),
        manifest_version: manifest["manifest_version"].as_u64().unwrap_or(2),
        ..Details::default()
    }
}

/// The path of an icon, or of the largest of several by size.
fn largest_icon(icons: &Value) -> Option<String> {
    if let Some(icon) = icons.as_str() {
        return Some(icon.to_string());
    }
    let icons = icons.as_object()?;
    let largest = icons
        .iter()
        .max_by_key(|(size, _)| size.parse::<u32>().unwrap_or_default());
    largest
        .and_then(|(_, icon)| icon.as_str())
        .map(str::to_string)
}

/// A manifest's text, its `__MSG_<key>__` placeholders read from the extension's default
/// locale's messages, whose keys ignore case.
fn localized(dir: &Path, manifest: &Value, text: &str) -> String {
    let Some(key) = text
        .strip_prefix("__MSG_")
        .and_then(|key| key.strip_suffix("__"))
    else {
        return text.to_string();
    };
    let locale = manifest["default_locale"].as_str().unwrap_or("en");
    let messages = std::fs::read(dir.join("_locales").join(locale).join("messages.json")).ok();
    let messages: Value = messages
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let message = messages.as_object().and_then(|messages| {
        let (_, message) = messages
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))?;
        message["message"].as_str()
    });
    message.unwrap_or(text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A directory of its own under the system's temporary directory, removed on drop.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("arbalete-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, path: &str, content: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn lists_the_extensions_the_user_installed() {
        let profile = TestDir::new("extensions");
        let preferences = json!({ "extensions": { "settings": {
            "dark": { "location": 1, "path": "dark/1.0_0", "disable_reasons": [], "from_webstore": true, "first_install_time": "13437699171529348" },
            "block": { "location": 1, "path": "block/2.0_0", "disable_reasons": [], "incognito": true },
            "off": { "location": 1, "path": "off/1.0_0", "disable_reasons": [1] },
            "pdf": { "location": 5, "path": "/framework/pdf" },
            "flag": { "location": 8, "path": "/somewhere/flag" },
        } } });
        profile.write("Secure Preferences", &preferences.to_string());
        profile.write(
            "Extensions/dark/1.0_0/manifest.json",
            r#"{ "name": "Dark Reader", "version": "4.9", "manifest_version": 3, "permissions": ["storage", "*://*/*"], "content_scripts": [{ "matches": ["<all_urls>"] }], "action": { "default_popup": "ui/popup.html", "default_icon": { "19": "i19.png", "38": "i38.png" } } }"#,
        );
        profile.write(
            "Extensions/block/2.0_0/manifest.json",
            r#"{ "name": "__MSG_extName__", "default_locale": "en", "icons": { "16": "/i16.png", "128": "i128.png" }, "options_ui": { "page": "options.html" } }"#,
        );
        profile.write(
            "Extensions/block/2.0_0/_locales/en/messages.json",
            r#"{ "extname": { "message": "uBlock Origin Lite" } }"#,
        );
        profile.write("Extensions/off/1.0_0/manifest.json", r#"{ "name": "Off" }"#);
        let list = installed(&profile.0);
        let names: Vec<_> = list
            .iter()
            .map(|extension| extension.name.as_str())
            .collect();
        assert_eq!(names, ["Dark Reader", "Off", "uBlock Origin Lite"]);
        assert!(list[0].enabled && !list[1].enabled && list[2].enabled);
        // Allowed in incognito only as the user allowed it.
        assert!(!list[0].incognito && !list[1].incognito && list[2].incognito);
        let list = [&list[0], &list[2]];
        assert_eq!(list[0].popup.as_deref(), Some("ui/popup.html"));
        assert_eq!(
            list[0].icon,
            Some(profile.0.join("Extensions/dark/1.0_0/i38.png"))
        );
        assert_eq!(list[1].popup, None);
        assert_eq!(list[1].options.as_deref(), Some("options.html"));
        assert_eq!(list[0].options, None);
        let details = &list[0].details;
        assert!(details.from_store && details.unpacked.is_none());
        assert_eq!(details.installed_at, Some(1_793_225_571_529));
        assert_eq!(details.permissions, ["storage"]);
        assert_eq!(details.sites, ["*://*/*", "<all_urls>"]);
        assert_eq!(
            (list[0].version.as_str(), details.manifest_version),
            ("4.9", 3)
        );
        assert_eq!(
            list[1].icon,
            Some(profile.0.join("Extensions/block/2.0_0/i128.png"))
        );
        assert!(installed(&profile.0.join("missing")).is_empty());
    }

    #[test]
    fn imports_only_the_extensions_the_user_added_from_the_web_store() {
        let profile = TestDir::new("importable");
        let preferences = json!({ "extensions": { "settings": {
            "store": { "location": 1, "path": "store/1.0_0", "from_webstore": true },
            "off": { "location": 1, "path": "off/1.0_0", "from_webstore": true, "disable_reasons": [1] },
            "default": { "location": 1, "path": "default/1.0_0", "from_webstore": true, "was_installed_by_default": true },
            "oem": { "location": 1, "path": "oem/1.0_0", "from_webstore": true, "was_installed_by_oem": true },
            "unpacked": { "location": 4, "path": "/Users/me/dev/ext" },
            "pdf": { "location": 5, "path": "/framework/pdf", "from_webstore": true },
        } } });
        profile.write("Secure Preferences", &preferences.to_string());
        for id in ["store", "off", "default", "oem"] {
            let manifest = format!(r#"{{ "name": "{id}" }}"#);
            profile.write(&format!("Extensions/{id}/1.0_0/manifest.json"), &manifest);
        }
        let ids: Vec<_> = importable(&profile.0).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["off", "store"]);
    }
}
