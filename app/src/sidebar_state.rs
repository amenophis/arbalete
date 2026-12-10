//! What the sidebar shows of the model, as the JSON the interface decodes (`AppState` in
//! app/macos/Models.swift): the Spaces, their pages of tabs and folders, and where the interface
//! loads their icons from. Both engines send it; each says what it knows of a tab's page.

use arbalete_core::favicon;
use arbalete_core::sidebar::{NodeId, NodeKind, ProfileId, Sidebar, Space, Tab};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The UI is served by the app itself under this origin, of its own scheme (app/src/scheme.rs).
pub const UI_ORIGIN: &str = "arb://ui/";

/// The sidebar's tree, each tab as `tab` makes it: a tab's JSON depends on its page, which
/// only the engine knows.
pub struct Tree<'a, F: Fn(NodeId, &Tab, ProfileId) -> Value> {
    pub sidebar: &'a Sidebar,
    pub tab: F,
}

impl<F: Fn(NodeId, &Tab, ProfileId) -> Value> Tree<'_, F> {
    /// A Space, with the library's glance at its pinned tabs.
    pub fn space(&self, space: &Space) -> Value {
        json!({
            "id": space.id,
            "title": space.title,
            "emoji": space_icon(space),
            "theme": space.theme,
            "profile": space.profile,
            "pinned": self.overview(space.pinned, space.profile),
        })
    }

    /// The profiles, which the sidebar's menus offer.
    pub fn profiles(&self) -> Vec<Value> {
        self.sidebar
            .profiles()
            .iter()
            .map(|p| json!({ "id": p.id, "name": p.name, "color": p.color }))
            .collect()
    }

    /// A Space's tabs and its profile's favorites. `roots` names the sections' containers, which
    /// the UI moves nodes into.
    pub fn page(&self, space: &Space) -> Value {
        let favorites = self
            .sidebar
            .favorites_of(space.id)
            .expect("a known profile");
        let profile = self
            .sidebar
            .profiles()
            .iter()
            .find(|p| p.id == space.profile);
        json!({
            "space": space.id,
            "selected": space.selected,
            "collapsed": space.collapsed,
            "roots": { "favorites": favorites, "pinned": space.pinned, "today": space.today },
            // Tabs and, like Arc's, splits.
            "favorites": self.items(favorites, space.profile),
            "favoritesHint": profile.is_some_and(|p| !p.favorites_hint_hidden),
            "pinned": self.items(space.pinned, space.profile),
            "today": self.items(space.today, space.profile),
        })
    }

    /// The tabs directly inside a container or a split.
    fn tabs(&self, parent: NodeId, profile: ProfileId) -> Vec<Value> {
        let node = self.sidebar.node(parent).expect("a known container");
        node.children
            .iter()
            .filter_map(|&id| match &self.sidebar.node(id)?.kind {
                NodeKind::Tab(tab) => Some((self.tab)(id, tab, profile)),
                _ => None,
            })
            .collect()
    }

    /// The library's glance at a Space's pinned tabs: its tabs and its folders, without their
    /// content, so that every Space may be sent on each update.
    fn overview(&self, parent: NodeId, profile: ProfileId) -> Vec<Value> {
        let node = self.sidebar.node(parent).expect("a known container");
        node.children
            .iter()
            .flat_map(|&id| match &self.sidebar.node(id).map(|node| &node.kind) {
                Some(NodeKind::Tab(tab)) => vec![(self.tab)(id, tab, profile)],
                Some(NodeKind::Folder { title, .. }) => {
                    vec![json!({ "id": id, "title": title, "folder": true })]
                }
                Some(NodeKind::Split) => self.tabs(id, profile),
                _ => Vec::new(),
            })
            .collect()
    }

    /// A folder's rows, a GitHub folder's with what each says of its result and whether it is
    /// new (decision 0013).
    fn github_items(&self, folder: NodeId, mut items: Vec<Value>) -> Vec<Value> {
        let children = &self.sidebar.node(folder).expect("a known folder").children;
        for (item, &id) in items.iter_mut().zip(children) {
            if let Some(status) = self.sidebar.github_status(id) {
                item["subtitle"] = json!(status);
            }
            if self.sidebar.github_unseen(id) {
                item["unseen"] = json!(true);
            }
        }
        items
    }

    /// The tabs and folders inside a container or a folder, folders with their own content.
    fn items(&self, parent: NodeId, profile: ProfileId) -> Vec<Value> {
        let node = self.sidebar.node(parent).expect("a known container");
        node.children
            .iter()
            .filter_map(|&id| match &self.sidebar.node(id)?.kind {
                NodeKind::Tab(tab) => Some((self.tab)(id, tab, profile)),
                NodeKind::Folder {
                    title,
                    expanded,
                    github,
                } => Some(json!({
                    "id": id,
                    "title": title,
                    "expanded": expanded,
                    "children": self.github_items(id, self.items(id, profile)),
                    // Its row warns when its last update failed or SSO hides results.
                    "github": github.as_ref().map(|github| json!({ "warning": github.warns() })),
                })),
                NodeKind::Split => Some(json!({ "id": id, "split": self.tabs(id, profile) })),
                NodeKind::Container => None,
            })
            .collect()
    }
}

/// The archived tabs as the library lists them, the most recent first, with their Space's name;
/// `shown` tells the address the user sees for a tab's.
pub fn archive(sidebar: &Sidebar, shown: impl Fn(&str) -> String) -> Value {
    let spaces = sidebar.spaces();
    sidebar
        .archive()
        .iter()
        .map(|archived| {
            let space = spaces.iter().find(|space| space.id == archived.space);
            let profile = space.map_or(sidebar.displayed().profile, |space| space.profile);
            json!({
                "url": shown(&archived.tab.url),
                "title": archived.tab.label(),
                "favicon": favicon_url(profile, &archived.tab),
                "space": space.map(|space| space.title.clone()),
                "archivedAt": archived.archived_at,
                "manual": archived.manual,
            })
        })
        .collect()
}

/// Where the UI loads a tab's icon from: the app serves the profile's cached icons (favicon_file),
/// from the UI's own origin so that the UI may read their pixels.
/// An Easel's is a drawing's symbol, as "symbol:<name>".
pub fn favicon_url(profile: ProfileId, tab: &Tab) -> Option<String> {
    if arbalete_core::easel::number(&tab.url).is_some() {
        return Some("symbol:scribble".into());
    }
    Some(icon_url(profile, tab.favicon.as_deref()?))
}

/// A Space's icon for the UI: a site's as "site:", an image as "image:", and where the UI loads
/// it from (icon_url).
pub fn space_icon(space: &Space) -> Option<String> {
    match space.cached_icon() {
        Some(source) => {
            let kind = if source.starts_with("image:") {
                "image"
            } else {
                "site"
            };
            Some(format!("{kind}:{}", icon_url(space.profile, source)))
        }
        None => space.emoji.clone(),
    }
}

/// Where the UI loads the cached icon `source` of `profile` from (favicon_url).
pub fn icon_url(profile: ProfileId, source: &str) -> String {
    let profile = serde_json::to_string(&profile).expect("an id");
    format!(
        "{UI_ORIGIN}favicon/{profile}/{}",
        favicon::file_name(source)
    )
}

/// Where the UI loads a page's icon from, for a list of history pages of `profile`: the one
/// Chromium found for it or its site (`favicon::chromium` of `found`, the directory of Chromium's
/// own data), cached in the profile's directory `dir`, or none without one.
pub fn page_icons(
    profile: ProfileId,
    dir: Option<PathBuf>,
    found: &Path,
) -> impl Fn(&str) -> Option<String> {
    let chromium = favicon::chromium(found);
    move |url| {
        let source = favicon::of_page(dir.as_deref()?, chromium.as_ref()?, url)?;
        Some(icon_url(profile, &source))
    }
}

/// The cached icon a UI path names (favicon_url), in the profile's directory `profile_dir` gives;
/// it may be missing.
pub fn favicon_file(path: &str, profile_dir: impl Fn(ProfileId) -> PathBuf) -> Option<PathBuf> {
    let (profile, name) = path.strip_prefix("favicon/")?.split_once('/')?;
    let profile: ProfileId = serde_json::from_str(profile).ok()?;
    favicon::is_file_name(name).then(|| profile_dir(profile).join(favicon::DIR).join(name))
}

#[cfg(test)]
mod tests {
    use super::{favicon_file, space_icon};
    use std::path::PathBuf;

    #[test]
    fn sends_a_space_site_icon_or_image_where_the_ui_loads_it_from() {
        let mut sidebar = arbalete_core::sidebar::Sidebar::default();
        let space = sidebar.spaces()[0].id;
        sidebar.set_space_emoji(space, "💼").unwrap();
        assert_eq!(space_icon(&sidebar.spaces()[0]).as_deref(), Some("💼"));
        let source = "https://a.example/favicon.ico";
        sidebar
            .set_space_emoji(space, &format!("site:{source}"))
            .unwrap();
        let profile = serde_json::to_string(&sidebar.spaces()[0].profile).unwrap();
        assert_eq!(
            space_icon(&sidebar.spaces()[0]),
            Some(format!(
                "site:arb://ui/favicon/{profile}/{}",
                arbalete_core::favicon::file_name(source)
            ))
        );
        let image = "image:d41d8cd98f00b204e9800998ecf8427e";
        sidebar.set_space_emoji(space, image).unwrap();
        assert_eq!(
            space_icon(&sidebar.spaces()[0]),
            Some(format!(
                "image:arb://ui/favicon/{profile}/{}",
                arbalete_core::favicon::file_name(image)
            ))
        );
    }

    #[test]
    fn serves_only_the_files_of_cached_icons() {
        for path in [
            "favicon/1/../../session.json",
            "favicon/x/d41d8cd98f00b204e9800998ecf8427e.png",
            "favicon/1/session.json",
            "favicon/1",
            "index.html",
        ] {
            assert_eq!(favicon_file(path, |_| PathBuf::new()), None, "{path}");
        }
    }
}
