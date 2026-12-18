//! The sidebar: profiles, Spaces and the tree of tabs and folders each Space holds.
//!
//! Every profile has a root container for its favorites, shared by the Spaces attached to it. Every
//! Space has two root containers: its pinned tabs and its "Today" tabs. Tabs, folders and splits are
//! nodes of a single tree, stored flat and linked by `parent` and `children`.
//!
//! Several Spaces can share one profile, and with it its web data and favorites. The sidebar, its
//! archived tabs and its URL routing are saved as JSON (crate::store); each profile's history is a
//! SQLite database of its own (crate::history).

use crate::github::{self, Item};
use crate::search::SearchEngine;
use crate::url_routing::{Destination, UrlRouting};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProfileId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpaceId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeId(u64);

/// Isolated web data (cookies, history, extensions), shared by the Spaces attached to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    #[serde(default)]
    pub color: Color,
    pub favorites: NodeId,
    /// The user dismissed the box inviting to drag tabs into the empty favorites; adding a
    /// favorite brings it back for when they are empty again.
    #[serde(default)]
    pub favorites_hint_hidden: bool,
    /// What the Command Bar searches with, in this profile's Spaces.
    #[serde(default)]
    pub search_engine: SearchEngine,
    /// The Command Bar suggests searches as text is typed, from the search engine: what is typed
    /// goes to it.
    #[serde(default = "yes")]
    pub search_suggestions: bool,
    /// The extensions whose buttons show by the address, by id, in the order they were pinned.
    #[serde(default)]
    pub pinned_extensions: Vec<String>,
    /// How long its "Today" tabs stay unshown before they are archived.
    #[serde(default)]
    pub archive_after: ArchiveAfter,
    /// Where its downloads go.
    #[serde(default)]
    pub download_location: DownloadLocation,
    /// An incognito window's, with its one Space: listed nowhere, never saved, and gone with
    /// the window (`Sidebar::open_incognito`).
    #[serde(skip)]
    pub incognito: bool,
}

/// A setting on by default, for profiles saved before it existed.
fn yes() -> bool {
    true
}

/// How many favorites a profile holds at most: the grid keeps 3 rows of 4 tiles.
pub const MAX_FAVORITES: usize = 12;
/// A split shows at most this many tabs side by side, like Arc's Split View.
pub const MAX_SPLIT_TABS: usize = 4;

/// The colors a profile or a Space can take: a small palette, which the UI draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    #[default]
    Purple,
    Blue,
    Green,
    Yellow,
    Orange,
    Red,
    Pink,
    Gray,
}

impl Color {
    /// Its value as `#rrggbb`, which the UI draws.
    pub fn hex(self) -> &'static str {
        match self {
            Color::Purple => "#6e56cf",
            Color::Blue => "#3e7bfa",
            Color::Green => "#30a46c",
            Color::Yellow => "#e5b800",
            Color::Orange => "#f76b15",
            Color::Red => "#e5484d",
            Color::Pink => "#d6409f",
            Color::Gray => "#8b8d98",
        }
    }
}

/// How a Space colors the window, like Arc's: up to three colors blended into a gradient, shown
/// over light or dark neutrals at an intensity, with grain over them. Without colors, the window
/// keeps its neutrals, without grain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// The first one leads, as `#rrggbb`.
    pub colors: Vec<String>,
    pub mode: Mode,
    /// How much the colors show over the neutrals, from 0 to 1.
    pub intensity: f64,
    /// How much grain shows, from 0 to 1.
    pub noise: f64,
}

/// Whether a theme takes the system's appearance or forces a light or dark one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Light,
    Dark,
}

/// A theme holds at most this many colors.
pub const MAX_THEME_COLORS: usize = 3;

impl Default for Theme {
    fn default() -> Self {
        Color::default().into()
    }
}

impl Theme {
    /// A new Space's theme until one is picked: the logo's colors (assets/icon.svg) at one
    /// saturation and lightness, which the theme picker's pad shows as they are.
    pub fn logo() -> Self {
        Theme {
            colors: vec!["#a352ff".into(), "#5289ff".into(), "#ff5252".into()],
            mode: Mode::Auto,
            intensity: 0.8,
            noise: 0.4,
        }
    }
}

/// A palette color shows faintly, as Spaces showed their color before themes.
impl From<Color> for Theme {
    fn from(color: Color) -> Self {
        Theme {
            colors: vec![color.hex().to_string()],
            mode: Mode::Auto,
            intensity: 0.25,
            noise: 0.0,
        }
    }
}

impl Theme {
    /// Whether the UI can paint it: at most three `#rrggbb` colors, and factors from 0 to 1.
    fn is_valid(&self) -> bool {
        let hex = |color: &String| {
            color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
        };
        self.colors.len() <= MAX_THEME_COLORS
            && self.colors.iter().all(hex)
            && (0.0..=1.0).contains(&self.intensity)
            && (0.0..=1.0).contains(&self.noise)
    }
}

/// A theme, or a palette color, which Spaces saved before themes had in `color`.
fn theme_or_color<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Theme, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Color(Color),
        Theme(Theme),
    }
    Ok(match Saved::deserialize(deserializer)? {
        Saved::Color(color) => color.into(),
        Saved::Theme(theme) => theme,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: SpaceId,
    pub title: String,
    /// Shown in the Space switcher instead of the title's initial.
    #[serde(default)]
    pub emoji: Option<String>,
    #[serde(default, alias = "color", deserialize_with = "theme_or_color")]
    pub theme: Theme,
    pub profile: ProfileId,
    pub pinned: NodeId,
    pub today: NodeId,
    /// The tab shown when the Space is displayed.
    pub selected: Option<NodeId>,
    /// The sidebar hides the Space's pinned tabs, like Arc's; "Today" tabs stay.
    #[serde(default)]
    pub collapsed: bool,
    /// A blank window's own Space, like Arc's standalone windows: listed nowhere, on an existing
    /// profile, saved with the window (`Sidebar::open_standalone`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub standalone: bool,
}

impl Space {
    /// The source of the cached icon the Space shows, kept in its emoji like a symbol as
    /// "symbol:<name>": a site's, stored as "site:<source>", a tab's favicon; or an image picked
    /// from disk, stored as "image:<md5 of its PNG>", its own source. Both are cached in its
    /// profile (favicon::path).
    pub fn cached_icon(&self) -> Option<&str> {
        let emoji = self.emoji.as_deref()?;
        emoji
            .strip_prefix("site:")
            .or_else(|| emoji.starts_with("image:").then_some(emoji))
    }
}

/// A Space deleted, with its tabs and folders and the links that opened in it, which
/// `Sidebar::restore_space` puts back.
#[derive(Clone, Debug)]
pub struct DeletedSpace {
    index: usize,
    space: Space,
    nodes: Vec<Node>,
    routes: Vec<Option<usize>>,
    /// The folder it was turned into (`Sidebar::space_to_folder`), and the one in it holding its
    /// "Today" tabs, whose rows `restore_space` takes back.
    folder: Option<(NodeId, Option<NodeId>)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub kind: NodeKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodeKind {
    /// A root: a profile's favorites, or a Space's pinned tabs or "Today" tabs.
    Container,
    Folder {
        title: String,
        expanded: bool,
        /// A GitHub folder's search, whose results are its tabs (decision 0013).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        github: Option<github::Folder>,
    },
    Tab(Tab),
    /// From two to `MAX_SPLIT_TABS` tabs side by side in one row, its children; it never holds
    /// fewer. Like Arc's, it may be a favorite. Its layout is apart (`Sidebar::split_layout`).
    Split,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    /// The tab selected when this one opened: closing this one returns to it.
    pub opener: Option<NodeId>,
    /// The url a pinned tab goes back to when it is closed.
    #[serde(default)]
    pub saved_url: Option<String>,
    /// The name the user gave the tab, shown instead of its page's title.
    #[serde(default)]
    pub name: Option<String>,
    /// The tab's page plays no sound.
    #[serde(default)]
    pub muted: bool,
    /// When the tab last showed, in milliseconds since the Unix epoch: unshown long enough, a
    /// "Today" tab is archived (Sidebar::archive_due).
    #[serde(default)]
    pub last_shown: Option<u64>,
}

/// Where a profile's downloads go, like Arc's: the Downloads folder, another folder, or wherever
/// the user says each time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadLocation {
    #[default]
    Downloads,
    Folder(String),
    Ask,
}

/// How long a profile's "Today" tabs stay unshown before they are archived.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArchiveAfter {
    Hour,
    SixHours,
    #[default]
    TwelveHours,
    Day,
    Week,
    Month,
    Never,
}

impl ArchiveAfter {
    pub const ALL: [Self; 7] = [
        Self::Hour,
        Self::SixHours,
        Self::TwelveHours,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::Never,
    ];

    /// The delay, in milliseconds, if tabs are archived at all.
    pub fn millis(self) -> Option<u64> {
        const HOUR: u64 = 60 * 60 * 1000;
        match self {
            Self::Hour => Some(HOUR),
            Self::SixHours => Some(6 * HOUR),
            Self::TwelveHours => Some(12 * HOUR),
            Self::Day => Some(24 * HOUR),
            Self::Week => Some(7 * 24 * HOUR),
            Self::Month => Some(30 * 24 * HOUR),
            Self::Never => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Hour => "1 hour",
            Self::SixHours => "6 hours",
            Self::TwelveHours => "12 hours",
            Self::Day => "24 hours",
            Self::Week => "7 days",
            Self::Month => "30 days",
            Self::Never => "Never",
        }
    }
}

/// A tab archived, which may be restored to its Space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Archived {
    pub tab: Tab,
    pub space: SpaceId,
    /// When it was archived, in milliseconds since the Unix epoch.
    pub archived_at: u64,
    /// Closed by the user rather than archived for being left aside, like Arc's "Manually
    /// Closed"; the tabs archived before it was kept count as left aside.
    #[serde(default)]
    pub manual: bool,
}

/// How many archived tabs are kept: the oldest go first.
pub const ARCHIVE_SIZE: usize = 1000;

impl Tab {
    /// A tab showing `url`, which it saves when `pinned`.
    fn new(url: &str, title: &str, pinned: bool) -> Self {
        Self {
            url: url.to_string(),
            title: title.to_string(),
            favicon: None,
            opener: None,
            saved_url: pinned.then(|| url.to_string()),
            name: None,
            muted: false,
            last_shown: None,
        }
    }

    /// Keeps only what the user gave the tab, its saved url and name, not what its page did.
    fn forget_page(&mut self) {
        *self = Self {
            saved_url: self.saved_url.take(),
            name: self.name.take(),
            ..Self::new("", "", false)
        };
    }

    /// What the sidebar calls the tab: its name, or its page's title.
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.title)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    UnknownProfile,
    UnknownSpace,
    UnknownNode,
    /// Only containers and folders hold other nodes.
    NotAContainer,
    NotATab,
    NotAFolder,
    /// Only pinned tabs have a url to go back to.
    NotPinned,
    /// Folders, profiles and Spaces keep a title to be told apart.
    EmptyTitle,
    /// A folder cannot move inside itself or one of its descendants.
    MoveIntoItself,
    /// Root containers cannot be moved or removed.
    RootNode,
    /// The browser always keeps a Space to open tabs in.
    LastSpace,
    /// A split joins different tabs, none a favorite, and a tab joins one split at a time.
    NotSplittable,
    /// A split holds at most `MAX_SPLIT_TABS` tabs.
    SplitFull,
    /// A profile holds at most `MAX_FAVORITES` favorites.
    FavoritesFull,
    /// A theme holds at most `MAX_THEME_COLORS` `#rrggbb` colors, and factors from 0 to 1.
    InvalidTheme,
    /// Profiles have different names, like Arc's.
    NameTaken,
    /// Like Arc's, the first profile, the Default one, cannot be deleted.
    DefaultProfile,
    /// Like Arc's, only a profile no Space uses can be deleted.
    ProfileInUse,
    /// Nothing goes in or out of an incognito window, which another window's drag could reach.
    Incognito,
}

/// What a window shows of the sidebar: its displayed Space, each Space's selected tab and the
/// folders it collapsed, which another window, showing the same Spaces and tabs, keeps apart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    displayed: Option<SpaceId>,
    selected: Vec<(SpaceId, Option<NodeId>)>,
    #[serde(default)]
    collapsed: Vec<NodeId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sidebar {
    profiles: Vec<Profile>,
    spaces: Vec<Space>,
    /// The Space the sidebar shows, `None` for the first one.
    #[serde(default)]
    displayed: Option<SpaceId>,
    nodes: HashMap<NodeId, Node>,
    next_id: u64,
    /// The tabs archived, the most recent first.
    #[serde(default)]
    archive: Vec<Archived>,
    /// Where the links other apps open go.
    #[serde(default)]
    url_routing: UrlRouting,
    /// How each split lays its tabs out, by split, when it differs from side by side in equal
    /// parts.
    #[serde(default)]
    splits: HashMap<NodeId, Layout>,
    /// The Space whose form is open (`create_draft_space`), which only naming it keeps: never
    /// saved, it does not outlive a quit or a crash.
    #[serde(skip)]
    draft: Option<SpaceId>,
    /// Opening a pull request no longer adds a GitHub folder to its Space (decision 0013).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    github_on_pull_request_off: bool,
}

/// How a split lays its tabs out: along one axis, each taking its factor of the room.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Layout {
    /// One above the other, rather than side by side.
    stacked: bool,
    /// Each tab's part of the room, by tab, which `split_layout` scales to add up to 1.
    factors: HashMap<NodeId, f64>,
}

/// How a split shows its tabs, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitLayout {
    /// One above the other, rather than side by side.
    pub stacked: bool,
    /// Each tab's part of the room, adding up to 1.
    pub factors: Vec<f64>,
}

impl Default for Sidebar {
    /// A first profile and a first Space, so the browser always has somewhere to open tabs.
    fn default() -> Self {
        let mut sidebar = Self::empty();
        let profile = sidebar.add_profile("Default");
        sidebar
            .add_space("Home", profile)
            .expect("the profile exists");
        sidebar
    }
}

impl Sidebar {
    /// A sidebar without profiles or Spaces, for importers to fill: it must have a Space before
    /// it is used.
    pub fn empty() -> Self {
        Self {
            profiles: Vec::new(),
            spaces: Vec::new(),
            displayed: None,
            nodes: HashMap::new(),
            next_id: 1,
            archive: Vec::new(),
            url_routing: UrlRouting::default(),
            splits: HashMap::new(),
            draft: None,
            github_on_pull_request_off: false,
        }
    }

    /// Where the links other apps open go.
    pub fn url_routing(&self) -> &UrlRouting {
        &self.url_routing
    }

    /// Replaces the routes and the default destination; a Space it does not know becomes the
    /// Space shown last.
    pub fn set_url_routing(&mut self, mut routing: UrlRouting) {
        let known: Vec<_> = self.spaces.iter().map(|s| s.id).collect();
        let destinations = routing
            .routes
            .iter_mut()
            .map(|route| &mut route.destination);
        for destination in destinations.chain([&mut routing.default]) {
            if let Destination::Space(space) = destination
                && !known.contains(space)
            {
                *destination = Destination::MostRecentSpace;
            }
        }
        self.url_routing = routing;
    }

    /// The profiles, but the incognito windows'.
    pub fn profiles(&self) -> &[Profile] {
        &self.profiles[..self.listed_profiles()]
    }

    /// Spaces in sidebar order, but the incognito and blank windows'.
    pub fn spaces(&self) -> &[Space] {
        &self.spaces[..self.listed_spaces()]
    }

    /// How many profiles are listed: the incognito ones come after them.
    fn listed_profiles(&self) -> usize {
        self.profiles
            .iter()
            .position(|p| p.incognito)
            .unwrap_or(self.profiles.len())
    }

    /// How many Spaces are listed: the blank windows' come after them, then the incognito
    /// windows'.
    fn listed_spaces(&self) -> usize {
        self.spaces
            .iter()
            .position(|s| self.is_apart(s.id))
            .unwrap_or(self.spaces.len())
    }

    /// Whether a Space is a window's own, an incognito or a blank one, which no other window
    /// shows.
    pub fn is_apart(&self, space: SpaceId) -> bool {
        self.is_incognito(space) || self.space(space).is_ok_and(|s| s.standalone)
    }

    /// Whether a Space is an incognito window's.
    pub fn is_incognito(&self, space: SpaceId) -> bool {
        self.space(space)
            .ok()
            .and_then(|s| self.profiles.iter().find(|p| p.id == s.profile))
            .is_some_and(|p| p.incognito)
    }

    /// Refuses to move or split `id` into `into`, a container or a tab, across an incognito
    /// window's edge, as a drag from another window could.
    fn check_incognito(&self, id: NodeId, into: NodeId) -> Result<(), Error> {
        let incognito = |node| {
            self.profile_of(node)
                .and_then(|id| self.profiles.iter().find(|p| p.id == id))
                .is_some_and(|p| p.incognito)
        };
        if incognito(id) == incognito(into) {
            Ok(())
        } else {
            Err(Error::Incognito)
        }
    }

    /// Whether a window showing the Space `shown` may show the tab or Space `space`: an
    /// incognito or blank window only its own, another none of theirs.
    pub fn reaches(&self, shown: SpaceId, space: SpaceId) -> bool {
        space == shown || !(self.is_apart(shown) || self.is_apart(space))
    }

    /// Opens a blank window's Space, like Arc's Blank Window: on `profile`, with its web
    /// data, its extensions and its sign-ins, but no other Space to switch to, and the app's own
    /// colors. Listed nowhere, it is saved while its window is open (`close_standalone`).
    pub fn open_standalone(&mut self, profile: ProfileId) -> Result<SpaceId, Error> {
        self.profile_mut(profile)?;
        let space = SpaceId(self.next_id());
        let pinned = self.insert(None, NodeKind::Container);
        let today = self.insert(None, NodeKind::Container);
        // After the listed Spaces and the other blank windows', before the incognito ones.
        let index = self
            .spaces
            .iter()
            .position(|s| self.is_incognito(s.id))
            .unwrap_or(self.spaces.len());
        self.spaces.insert(
            index,
            Space {
                id: space,
                title: "Blank Window".to_string(),
                emoji: None,
                theme: Theme::default(),
                profile,
                pinned,
                today,
                selected: None,
                collapsed: false,
                standalone: true,
            },
        );
        Ok(space)
    }

    /// Moves tabs or splits dragged out of the windows into a new blank window's Space, in their
    /// profile, like Arc's, and says what that window shows: the first of them. None from an
    /// incognito window, nor of several profiles, nor a favorite.
    pub fn take_into_standalone(&mut self, tabs: &[NodeId]) -> Result<View, Error> {
        let first = *tabs.first().ok_or(Error::NotATab)?;
        let profile = self.profile_of(first).ok_or(Error::UnknownNode)?;
        for &tab in tabs {
            self.check_tab(tab)?;
            if self.is_favorite(tab) || self.profile_of(tab) != Some(profile) {
                return Err(Error::NotATab);
            }
        }
        if self.profiles.iter().any(|p| p.id == profile && p.incognito) {
            return Err(Error::Incognito);
        }
        let space = self.open_standalone(profile)?;
        let today = self.space(space)?.today;
        for &tab in tabs {
            let row = self.row_of(tab);
            // A split carried once, by its first tab.
            if self.node(row).and_then(|n| n.parent) != Some(today) {
                self.move_node(row, today, usize::MAX)?;
            }
        }
        // The window they left no longer shows them.
        let left: Vec<_> = self
            .spaces
            .iter()
            .filter(|s| {
                s.selected
                    .is_some_and(|tab| self.space_of(tab) == Some(space))
            })
            .map(|s| s.id)
            .collect();
        for id in left {
            self.space_mut(id)?.selected = None;
        }
        Ok(self.view_on(space, first))
    }

    /// Forgets a blank window's Space as the window closes, its tabs archived, like Arc's: they
    /// can be restored, into the displayed Space.
    pub fn close_standalone(&mut self, space: SpaceId, now: u64) -> Result<(), Error> {
        if !self.space(space)?.standalone {
            return Err(Error::UnknownSpace);
        }
        let index = self.spaces.iter().position(|s| s.id == space);
        let space = self.spaces.remove(index.expect("a known Space"));
        if self.displayed == Some(space.id) {
            self.displayed = None;
        }
        let mut pending = vec![space.pinned, space.today];
        while let Some(id) = pending.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                self.splits.remove(&id);
                if let NodeKind::Tab(tab) = node.kind {
                    self.archive.insert(
                        0,
                        Archived {
                            tab,
                            space: space.id,
                            archived_at: now,
                            manual: true,
                        },
                    );
                }
                pending.extend(node.children);
            }
        }
        self.archive.truncate(ARCHIVE_SIZE);
        Ok(())
    }

    /// Opens an incognito window's profile and Space, after the others: the profile's web data
    /// is the app's to keep off the record.
    pub fn open_incognito(&mut self) -> SpaceId {
        let profile = ProfileId(self.next_id());
        let favorites = self.insert(None, NodeKind::Container);
        self.profiles.push(Profile {
            id: profile,
            name: "Incognito".to_string(),
            color: Color::Gray,
            favorites,
            favorites_hint_hidden: true,
            search_engine: SearchEngine::default(),
            search_suggestions: false,
            pinned_extensions: Vec::new(),
            archive_after: ArchiveAfter::Never,
            download_location: DownloadLocation::default(),
            incognito: true,
        });
        let space = SpaceId(self.next_id());
        let pinned = self.insert(None, NodeKind::Container);
        let today = self.insert(None, NodeKind::Container);
        self.spaces.push(Space {
            id: space,
            title: "Incognito".to_string(),
            emoji: None,
            theme: Theme {
                colors: vec!["#2b2b2e".to_string()],
                mode: Mode::Dark,
                intensity: 0.8,
                noise: 0.0,
            },
            profile,
            pinned,
            today,
            selected: None,
            collapsed: false,
            standalone: false,
        });
        space
    }

    /// Forgets an incognito window's Space and profile, with their tabs, as the window closes.
    pub fn close_incognito(&mut self, space: SpaceId) -> Result<(), Error> {
        if !self.is_incognito(space) {
            return Err(Error::UnknownSpace);
        }
        let index = self.spaces.iter().position(|s| s.id == space);
        let space = self.spaces.remove(index.expect("a known Space"));
        let profile = self.profiles.iter().position(|p| p.id == space.profile);
        let profile = self.profiles.remove(profile.expect("a known profile"));
        if self.displayed == Some(space.id) {
            self.displayed = None;
        }
        let mut pending = vec![space.pinned, space.today, profile.favorites];
        while let Some(id) = pending.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                self.splits.remove(&id);
                pending.extend(node.children);
            }
        }
        Ok(())
    }

    /// The sidebar to save: without the incognito windows' profiles, Spaces and tabs, nor a
    /// Space not named yet.
    pub fn saved(&self) -> Sidebar {
        let mut saved = self.clone();
        if let Some(draft) = saved.draft.take() {
            let _ = saved.delete_space(draft);
        }
        let incognito: Vec<_> = saved
            .spaces
            .iter()
            .filter(|s| saved.is_incognito(s.id))
            .map(|s| s.id)
            .collect();
        for space in incognito {
            saved.close_incognito(space).expect("an incognito Space");
        }
        saved
    }

    /// Checks the tree the operations rely on, which a file saved by an older version or edited
    /// by hand may break: a Space with a known profile and selecting a known tab, every node in
    /// exactly one place under a profile's or a Space's root container, splits of two to
    /// `MAX_SPLIT_TABS` tabs, tabs holding nothing, and ids below the next one. Says the first
    /// problem found.
    pub fn check_invariants(&self) -> Result<(), String> {
        if self.spaces.is_empty() {
            return Err("no Space".to_string());
        }
        let mut pending: Vec<(NodeId, Option<NodeId>)> =
            self.profiles.iter().map(|p| (p.favorites, None)).collect();
        for space in &self.spaces {
            if !self.profiles.iter().any(|p| p.id == space.profile) {
                return Err(format!("{:?} has an unknown profile", space.id));
            }
            if let Some(tab) = space.selected
                && !matches!(
                    self.nodes.get(&tab).map(|n| &n.kind),
                    Some(NodeKind::Tab(_))
                )
            {
                return Err(format!("{:?} selects {tab:?}, not a tab", space.id));
            }
            pending.extend([(space.pinned, None), (space.today, None)]);
        }
        let mut ids = (self.profiles.iter().map(|p| p.id.0))
            .chain(self.spaces.iter().map(|s| s.id.0))
            .chain(self.nodes.keys().map(|id| id.0));
        if ids.any(|id| id >= self.next_id) {
            return Err("an id is not below the next one".to_string());
        }
        let mut seen = std::collections::HashSet::new();
        while let Some((id, parent)) = pending.pop() {
            let Some(node) = self.nodes.get(&id) else {
                return Err(format!("{id:?} is unknown"));
            };
            if !seen.insert(id) {
                return Err(format!("{id:?} is in two places"));
            }
            if node.id != id || node.parent != parent {
                return Err(format!("{id:?} does not know its place"));
            }
            let tab = matches!(node.kind, NodeKind::Tab(_));
            let container = matches!(node.kind, NodeKind::Container);
            if container != parent.is_none() {
                return Err(format!("{id:?} is a root but no container, or the reverse"));
            }
            if tab && !node.children.is_empty() {
                return Err(format!("{id:?} is a tab holding nodes"));
            }
            if !tab && parent.is_some_and(|p| self.is_split(p)) {
                return Err(format!("{id:?} is in a split but no tab"));
            }
            if self.is_split(id) && !(2..=MAX_SPLIT_TABS).contains(&node.children.len()) {
                return Err(format!("{id:?} is a split of {} tabs", node.children.len()));
            }
            pending.extend(node.children.iter().map(|&child| (child, Some(id))));
        }
        if seen.len() != self.nodes.len() {
            return Err("a node is in no place".to_string());
        }
        Ok(())
    }

    /// The Space the sidebar shows: the first one until another is displayed.
    pub fn displayed(&self) -> &Space {
        self.displayed
            .and_then(|id| self.space(id).ok())
            .unwrap_or(&self.spaces[0])
    }

    /// Shows a Space in the sidebar, with the tab it had selected.
    pub fn display(&mut self, space: SpaceId) -> Result<(), Error> {
        self.space(space)?;
        self.displayed = Some(space);
        Ok(())
    }

    /// What the sidebar shows now, to show again with `set_view`.
    pub fn view(&self) -> View {
        View {
            displayed: self.displayed,
            selected: self.spaces.iter().map(|s| (s.id, s.selected)).collect(),
            collapsed: self
                .nodes
                .iter()
                .filter(|(_, node)| {
                    matches!(
                        node.kind,
                        NodeKind::Folder {
                            expanded: false,
                            ..
                        }
                    )
                })
                .map(|(id, _)| *id)
                .collect(),
        }
    }

    /// Shows what `view` holds, but the Spaces and tabs gone since; a Space it did not know
    /// shows no tab, a folder it did not know stays expanded.
    pub fn set_view(&mut self, view: &View) {
        for (id, node) in &mut self.nodes {
            if let NodeKind::Folder { expanded, .. } = &mut node.kind {
                *expanded = !view.collapsed.contains(id);
            }
        }
        self.displayed = view.displayed.filter(|&id| self.space(id).is_ok());
        let selected: HashMap<_, _> = view.selected.iter().copied().collect();
        // A tab another window moved out of a Space, by a drag, no longer shows in it; a favorite
        // of the Space's profile still does.
        let tabs: Vec<_> = self
            .spaces
            .iter()
            .map(|s| {
                selected.get(&s.id).copied().flatten().filter(|&tab| {
                    self.nodes.contains_key(&tab)
                        && match self.space_of(tab) {
                            Some(space) => space == s.id,
                            None => self.profile_of(tab) == Some(s.profile),
                        }
                })
            })
            .collect();
        for (space, tab) in self.spaces.iter_mut().zip(tabs) {
            space.selected = tab;
        }
    }

    /// What a new window shows: the displayed Space, without a selected tab.
    pub fn new_window_view(&self) -> View {
        let mut view = self.view();
        let displayed = self.displayed().id;
        for (space, tab) in &mut view.selected {
            if *space == displayed {
                *tab = None;
            }
        }
        view
    }

    /// The profile a Space is attached to.
    pub fn profile_of_space(&self, space: SpaceId) -> Option<ProfileId> {
        self.space(space).ok().map(|s| s.profile)
    }

    /// What a window showing `space` with `tab` selected in it shows.
    pub fn view_on(&self, space: SpaceId, tab: NodeId) -> View {
        let mut view = self.view_showing(space);
        for (id, selected) in &mut view.selected {
            if *id == space {
                *selected = Some(tab);
            }
        }
        view
    }

    /// What a window showing `space` shows: it, without a selected tab.
    pub fn view_showing(&self, space: SpaceId) -> View {
        let mut view = self.view();
        view.displayed = Some(space);
        for (id, tab) in &mut view.selected {
            if *id == space {
                *tab = None;
            }
        }
        view
    }

    /// The Space at `number` in sidebar order, counted from 1.
    pub fn space_at(&self, number: usize) -> Option<SpaceId> {
        self.spaces().get(number.checked_sub(1)?).map(|s| s.id)
    }

    /// The Space after the displayed one in sidebar order, or before it; none past the first or
    /// the last, as a swipe stops there.
    pub fn next_space(&self, forward: bool) -> Option<SpaceId> {
        // An incognito window shows only its Space.
        let index = self
            .spaces()
            .iter()
            .position(|s| s.id == self.displayed().id)?;
        let next = if forward {
            index + 1
        } else {
            index.checked_sub(1)?
        };
        self.spaces().get(next).map(|s| s.id)
    }

    /// The Space whose pinned or "Today" tabs hold a node; favorites belong to no Space.
    pub fn space_of(&self, id: NodeId) -> Option<SpaceId> {
        let root = self.ancestors(id).last()?;
        let space = self
            .spaces
            .iter()
            .find(|s| s.pinned == root || s.today == root);
        space.map(|s| s.id)
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    /// Every tab of every profile, in no order.
    pub fn tabs(&self) -> impl Iterator<Item = (NodeId, &Tab)> {
        self.nodes.values().filter_map(|node| match &node.kind {
            NodeKind::Tab(tab) => Some((node.id, tab)),
            _ => None,
        })
    }

    pub fn tab_mut(&mut self, id: NodeId) -> Option<&mut Tab> {
        match &mut self.nodes.get_mut(&id)?.kind {
            NodeKind::Tab(tab) => Some(tab),
            _ => None,
        }
    }

    pub fn add_profile(&mut self, name: &str) -> ProfileId {
        let id = ProfileId(self.next_id());
        let favorites = self.insert(None, NodeKind::Container);
        // The listed profiles come first.
        let listed = self.listed_profiles();
        self.profiles.insert(
            listed,
            Profile {
                id,
                name: name.to_string(),
                color: Color::default(),
                favorites,
                favorites_hint_hidden: false,
                search_engine: SearchEngine::default(),
                search_suggestions: true,
                pinned_extensions: Vec::new(),
                archive_after: ArchiveAfter::default(),
                download_location: DownloadLocation::default(),
                incognito: false,
            },
        );
        id
    }

    /// Creates a profile used by `spaces`, like Arc's Create a Profile dialog: none leaves it
    /// unused.
    pub fn create_profile(&mut self, name: &str, spaces: &[SpaceId]) -> Result<ProfileId, Error> {
        self.check_profile_name(None, name)?;
        if !spaces
            .iter()
            .all(|id| self.spaces().iter().any(|s| s.id == *id))
        {
            return Err(Error::UnknownSpace);
        }
        let profile = self.add_profile(name.trim());
        for &space in spaces {
            self.space_mut(space)?.profile = profile;
        }
        Ok(profile)
    }

    pub fn rename_profile(&mut self, id: ProfileId, name: &str) -> Result<(), Error> {
        self.profile_mut(id)?;
        self.check_profile_name(Some(id), name)?;
        self.profile_mut(id)?.name = name.trim().to_string();
        Ok(())
    }

    /// Deletes a profile no Space uses, with its favorites, like Arc's; never the first one, the
    /// Default one.
    pub fn delete_profile(&mut self, id: ProfileId) -> Result<(), Error> {
        let index = self.profiles().iter().position(|p| p.id == id);
        match index.ok_or(Error::UnknownProfile)? {
            0 => Err(Error::DefaultProfile),
            _ if self.spaces.iter().any(|s| s.profile == id) => Err(Error::ProfileInUse),
            index => {
                let profile = self.profiles.remove(index);
                let mut pending = vec![profile.favorites];
                while let Some(id) = pending.pop() {
                    if let Some(node) = self.nodes.remove(&id) {
                        self.splits.remove(&id);
                        pending.extend(node.children);
                    }
                }
                Ok(())
            }
        }
    }

    /// A profile's name is not blank, and no other profile has it, whatever the case.
    fn check_profile_name(&self, id: Option<ProfileId>, name: &str) -> Result<(), Error> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::EmptyTitle);
        }
        let taken = self
            .profiles()
            .iter()
            .any(|p| Some(p.id) != id && p.name.trim().to_lowercase() == name.to_lowercase());
        if taken {
            return Err(Error::NameTaken);
        }
        Ok(())
    }

    pub fn set_profile_color(&mut self, id: ProfileId, color: Color) -> Result<(), Error> {
        self.profile_mut(id)?.color = color;
        Ok(())
    }

    pub fn set_search_engine(&mut self, id: ProfileId, engine: SearchEngine) -> Result<(), Error> {
        self.profile_mut(id)?.search_engine = engine;
        Ok(())
    }

    /// Lets a profile's Command Bar suggest searches from its search engine, or not.
    pub fn set_search_suggestions(&mut self, id: ProfileId, on: bool) -> Result<(), Error> {
        self.profile_mut(id)?.search_suggestions = on;
        Ok(())
    }

    /// Pins an extension of a profile, its button then showing by the address, or unpins it.
    pub fn pin_extension(
        &mut self,
        id: ProfileId,
        extension: &str,
        pinned: bool,
    ) -> Result<(), Error> {
        let list = &mut self.profile_mut(id)?.pinned_extensions;
        list.retain(|pinned| pinned != extension);
        if pinned {
            list.push(extension.to_string());
        }
        Ok(())
    }

    pub fn add_space(&mut self, title: &str, profile: ProfileId) -> Result<SpaceId, Error> {
        if !self.profiles.iter().any(|p| p.id == profile) {
            return Err(Error::UnknownProfile);
        }
        let id = SpaceId(self.next_id());
        let pinned = self.insert(None, NodeKind::Container);
        let today = self.insert(None, NodeKind::Container);
        // The listed Spaces come first.
        let listed = self.listed_spaces();
        self.spaces.insert(
            listed,
            Space {
                id,
                title: title.to_string(),
                emoji: None,
                theme: Theme::logo(),
                profile,
                pinned,
                today,
                selected: None,
                collapsed: false,
                standalone: false,
            },
        );
        Ok(id)
    }

    /// Creates a Space at the end of the switcher and displays it.
    pub fn create_space(&mut self, title: &str, profile: ProfileId) -> Result<SpaceId, Error> {
        if title.trim().is_empty() {
            return Err(Error::EmptyTitle);
        }
        let space = self.add_space(title, profile)?;
        self.display(space)?;
        Ok(space)
    }

    /// Creates a Space like `create_space`, which stays only once named (`rename_space`).
    pub fn create_draft_space(
        &mut self,
        title: &str,
        profile: ProfileId,
    ) -> Result<SpaceId, Error> {
        let space = self.create_space(title, profile)?;
        self.draft = Some(space);
        Ok(space)
    }

    pub fn rename_space(&mut self, id: SpaceId, title: &str) -> Result<(), Error> {
        if title.trim().is_empty() {
            return Err(Error::EmptyTitle);
        }
        self.space_mut(id)?.title = title.to_string();
        if self.draft == Some(id) {
            self.draft = None;
        }
        Ok(())
    }

    /// Sets the Space's emoji; a blank one removes it, so the switcher shows the initial again.
    pub fn set_space_emoji(&mut self, id: SpaceId, emoji: &str) -> Result<(), Error> {
        let emoji = emoji.trim();
        self.space_mut(id)?.emoji = (!emoji.is_empty()).then(|| emoji.to_string());
        Ok(())
    }

    pub fn set_space_theme(&mut self, id: SpaceId, theme: Theme) -> Result<(), Error> {
        if !theme.is_valid() {
            return Err(Error::InvalidTheme);
        }
        self.space_mut(id)?.theme = theme;
        Ok(())
    }

    /// Hides the Space's pinned tabs in the sidebar, or shows them again.
    pub fn toggle_space(&mut self, id: SpaceId) -> Result<(), Error> {
        let space = self.space_mut(id)?;
        space.collapsed = !space.collapsed;
        Ok(())
    }

    /// Attaches a Space to another profile, whose web data and favorites it then shows.
    pub fn set_space_profile(&mut self, id: SpaceId, profile: ProfileId) -> Result<(), Error> {
        self.profile_mut(profile)?;
        self.space_mut(id)?.profile = profile;
        Ok(())
    }

    /// Moves a Space to `index` in sidebar order, counted once it has left its place; past the
    /// end, it goes last. The displayed Space stays displayed, though it may no longer be first.
    pub fn move_space(&mut self, id: SpaceId, index: usize) -> Result<(), Error> {
        self.displayed = Some(self.displayed().id);
        let from = self
            .spaces
            .iter()
            .position(|s| s.id == id)
            .ok_or(Error::UnknownSpace)?;
        if self.is_apart(id) {
            return Err(Error::UnknownSpace);
        }
        let space = self.spaces.remove(from);
        self.spaces.insert(index.min(self.listed_spaces()), space);
        Ok(())
    }

    /// Deletes a Space with its tabs and folders, but not the last one, and returns them for
    /// `restore_space`. Its neighbor, the next one or else the previous one, is displayed instead.
    pub fn delete_space(&mut self, id: SpaceId) -> Result<DeletedSpace, Error> {
        let index = self
            .spaces
            .iter()
            .position(|s| s.id == id)
            .ok_or(Error::UnknownSpace)?;
        if self.is_apart(id) {
            return Err(Error::UnknownSpace);
        }
        if self.listed_spaces() == 1 {
            return Err(Error::LastSpace);
        }
        if self.displayed().id == id {
            let next = if index + 1 < self.listed_spaces() {
                index + 1
            } else {
                index - 1
            };
            self.displayed = Some(self.spaces[next].id);
        }
        let space = self.spaces.remove(index);
        let routes = self.url_routing.forget_space(id);
        let mut nodes = Vec::new();
        let mut pending = vec![space.pinned, space.today];
        while let Some(id) = pending.pop() {
            let node = self.nodes.remove(&id).expect("children are known nodes");
            pending.extend(node.children.iter().copied());
            nodes.push(node);
        }
        self.deselect_removed();
        Ok(DeletedSpace {
            index,
            space,
            nodes,
            routes,
            folder: None,
        })
    }

    /// Puts a deleted Space back where it was, with its tabs, folders and links, and displays
    /// it, like Arc's ⌘Z after deleting one; not once its profile is gone.
    pub fn restore_space(&mut self, deleted: DeletedSpace) -> Result<SpaceId, Error> {
        if !self.profiles.iter().any(|p| p.id == deleted.space.profile) {
            return Err(Error::UnknownProfile);
        }
        let id = deleted.space.id;
        self.nodes
            .extend(deleted.nodes.into_iter().map(|node| (node.id, node)));
        let index = deleted.index.min(self.listed_spaces());
        self.spaces.insert(index, deleted.space);
        self.url_routing.remember_space(id, &deleted.routes);
        self.displayed = Some(id);
        // Turned into a folder, it takes back what the folder still holds.
        if let Some((folder, today)) = deleted.folder
            && self.folder_mut(folder).is_ok()
        {
            let (pinned, today_root) = self.space(id).map(|s| (s.pinned, s.today))?;
            if let Some(today) =
                today.filter(|today| self.nodes.get(today).and_then(|n| n.parent) == Some(folder))
            {
                for row in self.nodes[&today].children.clone() {
                    self.move_node(row, today_root, usize::MAX)?;
                }
                self.remove(today)?;
            }
            for row in self.nodes[&folder].children.clone() {
                self.move_node(row, pinned, usize::MAX)?;
            }
            self.remove(folder)?;
            // A tab back in its Space is no longer another's selected one.
            for index in 0..self.spaces.len() {
                let space = &self.spaces[index];
                if let Some(tab) = space.selected
                    && self.space_of(tab) != Some(space.id)
                {
                    self.spaces[index].selected = None;
                }
            }
        }
        Ok(id)
    }

    /// Turns a Space into a folder named after it, first among another Space's pinned tabs, like
    /// Arc's: its pinned rows, then its "Today" tabs in a "Today" folder, and displays that
    /// Space. Returns the Space deleted, for `restore_space` to undo it.
    pub fn space_to_folder(&mut self, id: SpaceId, into: SpaceId) -> Result<DeletedSpace, Error> {
        let (title, pinned, today) = self
            .space(id)
            .map(|s| (s.title.clone(), s.pinned, s.today))?;
        let target = self.space(into)?.pinned;
        if id == into || self.is_incognito(id) || self.is_incognito(into) {
            return Err(Error::UnknownSpace);
        }
        let folder = self.add_folder(target, &title)?;
        self.move_node(folder, target, 0)?;
        for row in self.nodes[&pinned].children.clone() {
            self.move_node(row, folder, usize::MAX)?;
        }
        let today_rows = self.nodes[&today].children.clone();
        let today = if today_rows.is_empty() {
            None
        } else {
            let today = self.add_folder(folder, "Today")?;
            for row in today_rows {
                self.move_node(row, today, usize::MAX)?;
            }
            Some(today)
        };
        let mut deleted = self.delete_space(id)?;
        deleted.folder = Some((folder, today));
        self.display(into)?;
        Ok(deleted)
    }

    /// Opens a tab at the end of the Space's "Today" tabs, from the Space's selected tab.
    pub fn open_tab(&mut self, space: SpaceId, url: &str) -> Result<NodeId, Error> {
        let space = self.space(space)?;
        let today = space.today;
        let tab = Tab {
            url: url.to_string(),
            title: url.to_string(),
            favicon: None,
            opener: space.selected,
            saved_url: None,
            name: None,
            muted: false,
            last_shown: None,
        };
        Ok(self.insert(Some(today), NodeKind::Tab(tab)))
    }

    /// Opens a tab from the Space's selected tab, as a link opened behind it: like Arc's, right
    /// under it, after the tabs already opened from it there. From a tab outside the "Today"
    /// tabs, a favorite or a pinned one, or from none, it opens as `open_tab` opens one.
    pub fn open_tab_below(&mut self, space: SpaceId, url: &str) -> Result<NodeId, Error> {
        let today = self.space(space)?.today;
        let opener = self.space(space)?.selected;
        let place = opener
            .filter(|&opener| self.ancestors(opener).any(|id| id == today))
            .and_then(|opener| {
                let (parent, index) = self.place_of(self.row_of(opener))?;
                let after = self.nodes[&parent].children[index + 1..]
                    .iter()
                    .take_while(|&&id| self.open_opener(id) == Some(opener))
                    .count();
                Some((parent, index + 1 + after))
            });
        let tab = self.open_tab(space, url)?;
        if let Some((parent, index)) = place {
            self.place(tab, today, parent, index);
        }
        Ok(tab)
    }

    /// Shows `tab` in `space`. A favorite is shown in whichever Space it is selected from.
    pub fn select(&mut self, space: SpaceId, tab: NodeId) -> Result<(), Error> {
        self.check_tab(tab)?;
        // A GitHub folder's new result is new no more.
        if let Some(url) = self.result_url(tab)
            && let Some(parent) = self.nodes[&tab].parent
            && let Some(github) = self.github_folder_mut(parent)
        {
            github.unseen.remove(&url);
        }
        let space = self.spaces.iter_mut().find(|s| s.id == space);
        space.ok_or(Error::UnknownSpace)?.selected = Some(tab);
        Ok(())
    }

    /// Adds a tab at the end of `parent`; a pinned tab saves its url, as when it is pinned.
    pub fn add_tab(&mut self, parent: NodeId, url: &str, title: &str) -> Result<NodeId, Error> {
        self.add_tab_at(parent, usize::MAX, url, title)
    }

    /// Adds a tab at `index` among `parent`'s children, or last past them, as `add_tab` does.
    pub fn add_tab_at(
        &mut self,
        parent: NodeId,
        index: usize,
        url: &str,
        title: &str,
    ) -> Result<NodeId, Error> {
        self.check_container(parent)?;
        self.check_room(parent)?;
        let tab = Tab::new(url, title, self.is_pinned(parent));
        self.show_favorites_hint(parent);
        let id = self.insert(None, NodeKind::Tab(tab));
        self.nodes.get_mut(&id).expect("just inserted").parent = Some(parent);
        let children = self.children_mut(parent);
        children.insert(index.min(children.len()), id);
        Ok(id)
    }

    /// Adds a split of these tabs, `(url, title)` in order, side by side in equal parts, last in
    /// `parent`, which may be favorites, for importers: from two to `MAX_SPLIT_TABS` tabs.
    pub fn add_split(&mut self, parent: NodeId, tabs: &[(&str, &str)]) -> Result<NodeId, Error> {
        self.check_container(parent)?;
        self.check_room(parent)?;
        match tabs.len() {
            0 | 1 => return Err(Error::NotSplittable),
            count if count > MAX_SPLIT_TABS => return Err(Error::SplitFull),
            _ => {}
        }
        self.show_favorites_hint(parent);
        let split = self.insert(Some(parent), NodeKind::Split);
        let pinned = self.is_pinned(split);
        for (url, title) in tabs {
            self.insert(Some(split), NodeKind::Tab(Tab::new(url, title, pinned)));
        }
        Ok(split)
    }

    /// Where a row is, to put it back there: its parent and its index among the parent's
    /// children; none for a tab in a split, which goes back beside another of its tabs instead.
    pub fn place_of(&self, id: NodeId) -> Option<(NodeId, usize)> {
        let parent = self.node(id)?.parent?;
        if self.is_split(parent) {
            return None;
        }
        let index = self.node(parent)?.children.iter().position(|&c| c == id)?;
        Some((parent, index))
    }

    /// Adds a new tab with `tab`'s url, title and icon at `index` among `parent`'s children, as
    /// `add_tab` adds one.
    pub fn duplicate(
        &mut self,
        tab: NodeId,
        parent: NodeId,
        index: usize,
    ) -> Result<NodeId, Error> {
        let Some(NodeKind::Tab(original)) = self.nodes.get(&tab).map(|node| &node.kind) else {
            return Err(Error::NotATab);
        };
        let Tab {
            url,
            title,
            favicon,
            ..
        } = original.clone();
        self.check_incognito(tab, parent)?;
        let copy = self.add_tab(parent, &url, &title)?;
        self.tab_mut(copy).expect("just added").favicon = favicon;
        let children = self.children_mut(parent);
        children.pop();
        children.insert(index.min(children.len()), copy);
        Ok(copy)
    }

    /// Adds a folder at the end of `parent`, which cannot be favorites: they hold only tabs.
    pub fn add_folder(&mut self, parent: NodeId, title: &str) -> Result<NodeId, Error> {
        self.check_container(parent)?;
        if self.profiles.iter().any(|p| p.favorites == parent) {
            return Err(Error::NotATab);
        }
        let folder = NodeKind::Folder {
            title: title.to_string(),
            expanded: true,
            github: None,
        };
        Ok(self.insert(Some(parent), folder))
    }

    /// Adds a GitHub folder, "Pull Requests", showing all of `github::LISTS`, at the end of
    /// `parent`, empty until `fill_github_folder` fills it.
    pub fn add_github_folder(&mut self, parent: NodeId) -> Result<NodeId, Error> {
        let folder = self.add_folder(parent, "Pull Requests")?;
        if let NodeKind::Folder { github, .. } =
            &mut self.nodes.get_mut(&folder).expect("added").kind
        {
            *github = Some(github::Folder {
                lists: github::LISTS
                    .iter()
                    .map(|list| list.key.to_string())
                    .collect(),
                ..Default::default()
            });
        }
        Ok(folder)
    }

    /// The GitHub folders and the searches they list.
    pub fn github_folders(&self) -> Vec<(NodeId, Vec<&'static github::List>)> {
        self.nodes
            .values()
            .filter_map(|node| match &node.kind {
                NodeKind::Folder {
                    github: Some(folder),
                    ..
                } => {
                    let lists = folder.lists.iter().filter_map(|key| github::list(key));
                    Some((node.id, lists.collect()))
                }
                _ => None,
            })
            .collect()
    }

    /// Shows a list in a GitHub folder too, or no more, in `github::LISTS`'s order; it always
    /// shows one.
    pub fn toggle_github_list(&mut self, folder: NodeId, key: &str) -> Result<(), Error> {
        let github = self.github_folder_mut(folder).ok_or(Error::NotAFolder)?;
        let shown = github.lists.iter().any(|list| list == key);
        if shown && github.lists.len() == 1 {
            return Ok(());
        }
        let lists = github::LISTS.iter().map(|list| list.key);
        github.lists = lists
            .filter(|&list| (list == key) != github.lists.iter().any(|shown| shown == list))
            .map(str::to_string)
            .collect();
        Ok(())
    }

    /// Makes a GitHub folder's tabs a search's results, in their order, but those the user
    /// removed and those merged or closed it did not hold: the tabs of results it already holds
    /// stay, with their pages, new results get pinned tabs, and the rest goes, but a tab shown. `sso` are the organizations whose single
    /// sign-on hides some, `now` the time in milliseconds since the Unix epoch. Returns whether
    /// anything its rows show changed.
    pub fn fill_github_folder(
        &mut self,
        folder: NodeId,
        items: &[Item],
        sso: &[String],
        now: u64,
    ) -> Result<bool, Error> {
        let Some(github) = self.github_folder(folder).cloned() else {
            return Err(Error::NotAFolder);
        };
        let before = self.nodes[&folder].children.clone();
        let held: Vec<_> = before
            .iter()
            .filter_map(|&id| self.result_url(id))
            .collect();
        // Like Arc's, a pull request merged or closed stays, saying so, but only one it showed
        // open: it never adds one.
        let shown = |item: &&Item| {
            let closed = matches!(item.status.as_deref(), Some("Merged" | "Closed"));
            !github.hidden.contains(&item.url)
                && github::repository(&item.url)
                    .is_none_or(|repository| !github.hidden_repositories.contains(&repository))
                && (!closed || held.contains(&item.url))
        };
        let mut kept = Vec::new();
        let mut unseen = github.unseen.clone();
        for item in items.iter().filter(shown) {
            let found = before.iter().copied().find(|&id| {
                !kept.contains(&id)
                    && matches!(&self.nodes[&id].kind,
                        NodeKind::Tab(tab) if tab.saved_url.as_ref().unwrap_or(&tab.url) == &item.url)
            });
            kept.push(found.unwrap_or_else(|| {
                // New, unless the folder was empty: a result is new to what it showed.
                if !before.is_empty() {
                    unseen.insert(item.url.clone());
                }
                let tab = Tab::new(&item.url, &item.title, true);
                self.insert(None, NodeKind::Tab(tab))
            }));
        }
        // A tab shown stays last until it is not, so that a result read is not taken away.
        let shown = |id: &NodeId| self.spaces.iter().any(|space| space.selected == Some(*id));
        let stays: Vec<_> = before
            .iter()
            .filter(|id| !kept.contains(id) && shown(id))
            .copied()
            .collect();
        kept.extend(stays);
        let statuses: BTreeMap<_, _> = items
            .iter()
            .filter_map(|item| Some((item.url.clone(), item.status.clone()?)))
            .collect();
        unseen.retain(|url| items.iter().any(|item| &item.url == url));
        let sso: BTreeSet<_> = sso.iter().cloned().collect();
        let told = github.statuses != statuses
            || github.unseen != unseen
            || github.sso != sso
            || github.failed;
        let github = self.github_folder_mut(folder).expect("a GitHub folder");
        github.statuses = statuses;
        github.unseen = unseen;
        github.sso = sso;
        github.fetched = Some(now);
        github.failed = false;
        if kept == before {
            return Ok(told);
        }
        for &id in &kept {
            self.nodes.get_mut(&id).expect("a kept tab").parent = Some(folder);
        }
        let gone: Vec<_> = before.into_iter().filter(|id| !kept.contains(id)).collect();
        *self.children_mut(folder) = kept.into_iter().chain(gone.iter().copied()).collect();
        for id in gone {
            self.drop_node(id)?;
        }
        Ok(true)
    }

    /// Notes that a GitHub folder's update failed; returns whether it had not already.
    pub fn fail_github_folder(&mut self, folder: NodeId) -> Result<bool, Error> {
        let github = self.github_folder_mut(folder).ok_or(Error::NotAFolder)?;
        Ok(!std::mem::replace(&mut github.failed, true))
    }

    /// The repositories of a GitHub folder's results and those it hides, sorted, each with
    /// whether the folder shows it.
    pub fn github_repositories(&self, folder: NodeId) -> Vec<(String, bool)> {
        let Some(github) = self.github_folder(folder) else {
            return Vec::new();
        };
        let shown = self.nodes[&folder]
            .children
            .iter()
            .filter_map(|&id| github::repository(&self.result_url(id)?));
        let mut repositories: Vec<_> = shown
            .filter(|repository| !github.hidden_repositories.contains(repository))
            .map(|repository| (repository, true))
            .chain(
                github
                    .hidden_repositories
                    .iter()
                    .map(|r| (r.clone(), false)),
            )
            .collect();
        repositories.sort();
        repositories.dedup();
        repositories
    }

    /// Hides a repository's results from a GitHub folder, its tabs going at once, or shows them
    /// again from the next refresh.
    pub fn toggle_github_repository(
        &mut self,
        folder: NodeId,
        repository: &str,
    ) -> Result<(), Error> {
        let github = self.github_folder_mut(folder).ok_or(Error::NotAFolder)?;
        if github.hidden_repositories.remove(repository) {
            return Ok(());
        }
        github.hidden_repositories.insert(repository.to_string());
        let gone: Vec<_> = self.nodes[&folder]
            .children
            .iter()
            .copied()
            .filter(|&id| {
                self.result_url(id)
                    .and_then(|url| github::repository(&url))
                    .as_deref()
                    == Some(repository)
            })
            .collect();
        for id in gone {
            self.drop_node(id)?;
        }
        Ok(())
    }

    /// What a GitHub folder's row says of its result, if `tab` is one: merged, a draft…
    pub fn github_status(&self, tab: NodeId) -> Option<&str> {
        let github = self.github_folder(self.nodes.get(&tab)?.parent?)?;
        github
            .statuses
            .get(&self.result_url(tab)?)
            .map(String::as_str)
    }

    /// Whether `tab` is a GitHub folder's result new since its first ones, not shown since.
    pub fn github_unseen(&self, tab: NodeId) -> bool {
        let github = self
            .nodes
            .get(&tab)
            .and_then(|node| self.github_folder(node.parent?));
        github.is_some_and(|github| {
            self.result_url(tab)
                .is_some_and(|url| github.unseen.contains(&url))
        })
    }

    /// Whether opening a pull request adds a GitHub folder to its Space without one.
    pub fn github_on_pull_request(&self) -> bool {
        !self.github_on_pull_request_off
    }

    pub fn set_github_on_pull_request(&mut self, on: bool) {
        self.github_on_pull_request_off = !on;
    }

    /// Where a GitHub folder goes, like Arc's, as `tab` opens a pull request: its Space's pinned
    /// tabs, unless the Space has one or the user turned that off.
    pub fn github_folder_wanted(&self, tab: NodeId) -> Option<NodeId> {
        let space = self.space_of(tab)?;
        let has_one = self
            .github_folders()
            .iter()
            .any(|&(folder, _)| self.space_of(folder) == Some(space));
        (self.github_on_pull_request() && !has_one)
            .then(|| self.space(space).ok().map(|s| s.pinned))?
    }

    /// The page of a GitHub folder's result: its tab's saved url.
    fn result_url(&self, id: NodeId) -> Option<String> {
        match &self.nodes.get(&id)?.kind {
            NodeKind::Tab(tab) => Some(tab.saved_url.clone().unwrap_or_else(|| tab.url.clone())),
            _ => None,
        }
    }

    /// What a GitHub folder keeps, if `id` is one.
    pub fn github_folder(&self, id: NodeId) -> Option<&github::Folder> {
        match &self.nodes.get(&id)?.kind {
            NodeKind::Folder { github, .. } => github.as_ref(),
            _ => None,
        }
    }

    fn github_folder_mut(&mut self, id: NodeId) -> Option<&mut github::Folder> {
        match &mut self.nodes.get_mut(&id)?.kind {
            NodeKind::Folder { github, .. } => github.as_mut(),
            _ => None,
        }
    }

    pub fn rename_folder(&mut self, id: NodeId, new_title: &str) -> Result<(), Error> {
        if new_title.trim().is_empty() {
            return Err(Error::EmptyTitle);
        }
        let (title, _) = self.folder_mut(id)?;
        *title = new_title.to_string();
        Ok(())
    }

    /// Renames a folder, or a tab: a blank name gives a tab its page's title back.
    pub fn rename(&mut self, id: NodeId, name: &str) -> Result<(), Error> {
        if self.folder_mut(id).is_ok() {
            return self.rename_folder(id, name);
        }
        let tab = self.tab_mut(id).ok_or(Error::NotATab)?;
        let name = name.trim();
        tab.name = (!name.is_empty()).then(|| name.to_string());
        Ok(())
    }

    /// Changes the url a pinned tab goes back to when it is closed.
    pub fn set_saved_url(&mut self, tab: NodeId, url: &str) -> Result<(), Error> {
        self.check_tab(tab)?;
        if !self.is_pinned(tab) {
            return Err(Error::NotPinned);
        }
        let url = url.trim();
        if url.is_empty() {
            return Err(Error::EmptyTitle);
        }
        self.tab_mut(tab).expect("a tab").saved_url = Some(url.to_string());
        Ok(())
    }

    /// Mutes a tab, or gives it its sound back, and returns whether it is muted.
    pub fn toggle_mute(&mut self, tab: NodeId) -> Result<bool, Error> {
        let tab = self.tab_mut(tab).ok_or(Error::NotATab)?;
        tab.muted = !tab.muted;
        Ok(tab.muted)
    }

    /// Collapses an expanded folder, or expands a collapsed one.
    pub fn toggle_folder(&mut self, id: NodeId) -> Result<(), Error> {
        let (_, expanded) = self.folder_mut(id)?;
        *expanded = !*expanded;
        Ok(())
    }

    /// Moves a tab or a folder, with its content, to `index` among `parent`'s children. Tabs that
    /// become pinned save their url, tabs that stop being pinned forget it. Favorites hold only
    /// tabs and splits.
    pub fn move_node(&mut self, id: NodeId, parent: NodeId, index: usize) -> Result<(), Error> {
        let old_parent = self.movable(id)?;
        self.check_container(parent)?;
        self.check_incognito(id, parent)?;
        if self.ancestors(parent).any(|ancestor| ancestor == id) {
            return Err(Error::MoveIntoItself);
        }
        if !self.is_tab(id)
            && !self.is_split(id)
            && self.profiles.iter().any(|p| p.favorites == parent)
        {
            return Err(Error::NotATab);
        }
        if parent != old_parent {
            self.check_room(parent)?;
        }
        self.place(id, old_parent, parent, index);
        Ok(())
    }

    /// Hides the box inviting to drag tabs into the empty favorites of the Space's profile.
    pub fn hide_favorites_hint(&mut self, space: SpaceId) -> Result<(), Error> {
        let profile = self.space(space)?.profile;
        self.profile_mut(profile)?.favorites_hint_hidden = true;
        Ok(())
    }

    /// Puts `tab` beside `target` in a split taking `target`'s place, `target` first, or right
    /// after `target` in the split it is in, with an equal part of the room, like Arc's. A tab
    /// moved out of another split leaves it, and a split left with one tab becomes that tab.
    pub fn split(&mut self, tab: NodeId, target: NodeId) -> Result<NodeId, Error> {
        self.split_beside(tab, target, false)
    }

    /// Puts `tab` beside `target` in a split as `split` does, but before it with `before`.
    pub fn split_beside(
        &mut self,
        tab: NodeId,
        target: NodeId,
        before: bool,
    ) -> Result<NodeId, Error> {
        self.check_tab(tab)?;
        self.check_tab(target)?;
        self.check_incognito(tab, target)?;
        let parent = self.movable(target)?;
        if tab == target || self.is_favorite(target) || self.row_of(tab) == self.row_of(target) {
            return Err(Error::NotSplittable);
        }
        if self.is_split(parent) {
            return self.join(tab, parent, target, before);
        }
        let index = self.nodes[&parent]
            .children
            .iter()
            .position(|&id| id == target);
        let split = self.insert(None, NodeKind::Split);
        self.nodes.get_mut(&split).expect("just inserted").parent = Some(parent);
        self.children_mut(parent)
            .insert(index.expect("a child of its parent"), split);
        self.place(target, parent, split, 0);
        let from = self.movable(tab)?;
        self.place(tab, from, split, usize::from(!before));
        Ok(split)
    }

    /// Adds `tab` to `split`, right after `target`, or right before it with `before`, with an
    /// equal part of the room: the other tabs give it up in proportion to theirs.
    fn join(
        &mut self,
        tab: NodeId,
        split: NodeId,
        target: NodeId,
        before: bool,
    ) -> Result<NodeId, Error> {
        let count = self.nodes[&split].children.len() + 1;
        if count > MAX_SPLIT_TABS {
            return Err(Error::SplitFull);
        }
        let factors = self.split_layout(split).factors;
        let index = self.nodes[&split]
            .children
            .iter()
            .position(|&id| id == target);
        let from = self.movable(tab)?;
        let index = index.expect("a tab of the split") + usize::from(!before);
        self.place(tab, from, split, index);
        let share = 1.0 / count as f64;
        let children = self.nodes[&split].children.clone();
        let mut others = factors.into_iter();
        let layout = self.splits.entry(split).or_default();
        layout.factors = children
            .into_iter()
            .map(|id| {
                let factor = if id == tab {
                    share
                } else {
                    others.next().unwrap_or(share) * (1.0 - share)
                };
                (id, factor)
            })
            .collect();
        Ok(split)
    }

    /// How `split` lays its tabs out, in order: side by side in equal parts unless changed.
    pub fn split_layout(&self, split: NodeId) -> SplitLayout {
        let children = self
            .nodes
            .get(&split)
            .map_or(&[][..], |node| &node.children[..]);
        let layout = self.splits.get(&split);
        let equal = 1.0 / children.len().max(1) as f64;
        let factors: Vec<f64> = children
            .iter()
            .map(|id| {
                layout
                    .and_then(|layout| layout.factors.get(id))
                    .copied()
                    .filter(|factor| factor.is_finite() && *factor > 0.0)
                    .unwrap_or(equal)
            })
            .collect();
        let sum: f64 = factors.iter().sum();
        SplitLayout {
            stacked: layout.is_some_and(|layout| layout.stacked),
            factors: factors.iter().map(|factor| factor / sum).collect(),
        }
    }

    /// Gives `split`'s tabs these parts of the room, in order, scaled to add up to 1.
    pub fn set_split_factors(&mut self, split: NodeId, factors: &[f64]) -> Result<(), Error> {
        let children = self.split_children(split)?;
        if factors.len() != children.len() || factors.iter().any(|f| !f.is_finite() || *f <= 0.0) {
            return Err(Error::NotSplittable);
        }
        let sum: f64 = factors.iter().sum();
        let layout = self.splits.entry(split).or_default();
        layout.factors = children
            .into_iter()
            .zip(factors.iter().map(|f| f / sum))
            .collect();
        Ok(())
    }

    /// Lays `split`'s tabs out one above the other, or side by side again.
    pub fn set_split_stacked(&mut self, split: NodeId, stacked: bool) -> Result<(), Error> {
        self.split_children(split)?;
        self.splits.entry(split).or_default().stacked = stacked;
        Ok(())
    }

    fn split_children(&self, split: NodeId) -> Result<Vec<NodeId>, Error> {
        if !self.is_split(split) {
            return Err(Error::UnknownNode);
        }
        Ok(self.nodes[&split].children.clone())
    }

    /// Puts a copy of `tab` beside `target` in a split, as `split` puts `tab` itself.
    pub fn split_duplicate(
        &mut self,
        tab: NodeId,
        target: NodeId,
        before: bool,
    ) -> Result<NodeId, Error> {
        let parent = self.movable(target)?;
        let copy = self.duplicate(tab, parent, usize::MAX)?;
        self.split_beside(copy, target, before).inspect_err(|_| {
            self.remove(copy).expect("just added");
        })
    }

    /// The row a tab shows in: its split, if any, else the tab itself.
    pub fn row_of(&self, tab: NodeId) -> NodeId {
        let parent = self.nodes.get(&tab).and_then(|node| node.parent);
        parent.filter(|&p| self.is_split(p)).unwrap_or(tab)
    }

    /// The tab of `tab`'s split that `split_beside` puts it back beside, once it has left: the
    /// tab before it, or the one after it, `true`, when it comes first. None outside a split.
    pub fn split_neighbor(&self, tab: NodeId) -> Option<(NodeId, bool)> {
        let split = self.row_of(tab);
        let tabs = &self.nodes.get(&split).filter(|_| split != tab)?.children;
        let index = tabs.iter().position(|&id| id == tab)?;
        match index.checked_sub(1) {
            Some(before) => Some((tabs[before], false)),
            None => tabs.get(1).map(|&after| (after, true)),
        }
    }

    /// The tab to show once `tab` is closed: the tab it was opened from if still open, else the
    /// next tab in its container, else the previous one.
    pub fn next_after_close(&self, tab: NodeId) -> Option<NodeId> {
        if let Some(opener) = self.open_opener(tab) {
            return Some(opener);
        }
        let siblings = &self.nodes.get(&self.nodes.get(&tab)?.parent?)?.children;
        let tabs: Vec<_> = siblings
            .iter()
            .copied()
            .filter(|&id| id == tab || self.is_tab(id))
            .collect();
        let index = tabs.iter().position(|&id| id == tab)?;
        tabs.get(index + 1)
            .or(index.checked_sub(1).and_then(|i| tabs.get(i)))
            .copied()
    }

    /// The tab after the Space's selected one, or before it, in the order the sidebar shows tabs:
    /// pinned tabs, those of expanded folders included, then "Today" tabs, wrapping around at the
    /// ends. Favorites and tabs hidden in collapsed folders are left out; from one of them, or
    /// from no selection, the first tab, or the last.
    pub fn next_tab(&self, space: SpaceId, forward: bool) -> Option<NodeId> {
        let space = self.space(space).ok()?;
        let mut tabs = Vec::new();
        self.push_visible_tabs(space.pinned, &mut tabs);
        self.push_visible_tabs(space.today, &mut tabs);
        if !forward {
            tabs.reverse();
        }
        let selected = space.selected;
        let next = tabs
            .iter()
            .position(|&id| Some(id) == selected)
            .map_or(0, |i| i + 1);
        tabs.get(next).or(tabs.first()).copied()
    }

    /// The tab of the item at `number`, counted from 1 in the order the sidebar shows its items,
    /// as ⌘1 to ⌘9 go to them: the favorites of the Space's profile when `favorites`, then its
    /// pinned tabs, those of expanded folders included, then its "Today" tabs. A split counts as
    /// one item, shown with its first tab. 9 is the last item, unless `ninth`.
    pub fn sidebar_item(
        &self,
        space: SpaceId,
        number: usize,
        favorites: bool,
        ninth: bool,
    ) -> Option<NodeId> {
        let mut items = Vec::new();
        if favorites {
            self.push_items(self.favorites_of(space)?, &mut items);
        }
        let space = self.space(space).ok()?;
        self.push_items(space.pinned, &mut items);
        self.push_items(space.today, &mut items);
        if number == 9 && !ninth {
            return items.last().copied();
        }
        items.get(number.checked_sub(1)?).copied()
    }

    /// The favorites of the Space's profile, which its Space shows.
    pub fn favorites_of(&self, space: SpaceId) -> Option<NodeId> {
        let profile = self.space(space).ok()?.profile;
        let profile = self.profiles.iter().find(|p| p.id == profile)?;
        Some(profile.favorites)
    }

    /// The profile whose web data shows a node: the profile of its favorites, or of its Space.
    pub fn profile_of(&self, id: NodeId) -> Option<ProfileId> {
        let root = self.ancestors(id).last()?;
        if let Some(profile) = self.profiles.iter().find(|p| p.favorites == root) {
            return Some(profile.id);
        }
        Some(self.space(self.space_of(id)?).ok()?.profile)
    }

    pub fn is_favorite(&self, id: NodeId) -> bool {
        // A tab of a favorite split is a favorite too.
        let parent = self
            .nodes
            .get(&self.row_of(id))
            .and_then(|node| node.parent);
        self.profiles.iter().any(|p| Some(p.favorites) == parent)
    }

    /// Whether `id` is among a Space's pinned tabs, directly or in a folder.
    pub fn is_pinned(&self, id: NodeId) -> bool {
        self.spaces
            .iter()
            .any(|space| self.ancestors(id).any(|ancestor| ancestor == space.pinned))
    }

    /// Pins a "Today" tab at the end of the Space's pinned tabs, or moves a pinned tab back to the
    /// top of "Today". Favorites stay where they are.
    pub fn toggle_pin(&mut self, space: SpaceId, tab: NodeId) -> Result<(), Error> {
        let (pinned, today) = self.space(space).map(|s| (s.pinned, s.today))?;
        if !self.is_tab(tab) {
            return Err(Error::NotATab);
        }
        let row = self.row_of(tab);
        if self.ancestors(tab).any(|id| id == today) {
            self.move_node(row, pinned, usize::MAX)
        } else if self.ancestors(tab).any(|id| id == pinned) {
            self.move_node(row, today, 0)
        } else {
            Ok(())
        }
    }

    /// Moves a tab, with the split it is in, to the end of another Space's "Today" tabs, unpinned,
    /// or a folder, with what it holds, to the end of its pinned tabs, and deselects what moved
    /// in the Space it leaves. Favorites belong to no Space: they stay where they are, like a
    /// node moved to its own Space.
    pub fn move_to_space(&mut self, id: NodeId, space: SpaceId) -> Result<(), Error> {
        let (pinned, today) = self.space(space).map(|s| (s.pinned, s.today))?;
        // Nothing goes in or out of an incognito window.
        let from = self.space_of(id);
        if self.is_incognito(space) || from.is_some_and(|from| self.is_incognito(from)) {
            return Err(Error::UnknownSpace);
        }
        let (row, to) = if self.folder_mut(id).is_ok() {
            (id, pinned)
        } else {
            self.check_tab(id)?;
            (self.row_of(id), today)
        };
        let Some(from) = self.space_of(id).filter(|&from| from != space) else {
            return Ok(());
        };
        self.move_node(row, to, usize::MAX)?;
        let selected = self.space(from)?.selected;
        if selected.is_some_and(|selected| self.ancestors(selected).any(|id| id == row)) {
            self.space_mut(from)?.selected = None;
        }
        Ok(())
    }

    /// Moves tabs, with their splits, and folders, in the sidebar's order, to another Space, like
    /// Arc's New Space… from a selection: a folder or a pinned tab to the end of its pinned tabs,
    /// a "Today" tab to the end of its "Today" tabs. Returns what moved. Favorites stay where they
    /// are.
    pub fn move_all_to_space(
        &mut self,
        ids: &[NodeId],
        space: SpaceId,
    ) -> Result<Vec<NodeId>, Error> {
        let pinned = self.space(space)?.pinned;
        let rows = self.rows_of(ids);
        for &(id, row) in &rows {
            if self.space_of(row) == Some(space) {
                continue;
            }
            let was_pinned = self.is_pinned(row);
            self.move_to_space(id, space)?;
            if was_pinned && self.is_tab(id) {
                self.move_node(row, pinned, usize::MAX)?;
            }
        }
        Ok(rows.into_iter().map(|(id, _)| id).collect())
    }

    /// Puts tabs, with their splits, and folders in a new folder of their Space, in the sidebar's
    /// order, like Arc's "New Folder with N Items": the new folder takes the place of the first
    /// of them if it is pinned, else goes at the end of the pinned tabs. Favorites stay where
    /// they are, and so does what is in another Space than the first one.
    pub fn folder_with(&mut self, ids: &[NodeId], title: &str) -> Result<NodeId, Error> {
        let rows = self.rows_of(ids);
        let &(_, first) = rows.first().ok_or(Error::NotATab)?;
        let space = self.space_of(first).ok_or(Error::UnknownNode)?;
        let (parent, index) = if self.is_pinned(first) {
            self.place_of(first).ok_or(Error::UnknownNode)?
        } else {
            (self.space(space)?.pinned, usize::MAX)
        };
        let folder = self.add_folder(parent, title)?;
        self.move_node(folder, parent, index)?;
        for (_, row) in rows {
            if self.space_of(row) == Some(space) {
                self.move_node(row, folder, usize::MAX)?;
            }
        }
        Ok(folder)
    }

    /// The Spaces' tabs and folders among `ids`, in the sidebar's order, each with its row, the
    /// split a tab is in or the folder itself, but for what moves with a row before it.
    fn rows_of(&self, ids: &[NodeId]) -> Vec<(NodeId, NodeId)> {
        let mut order = Vec::new();
        for space in &self.spaces {
            self.push_nodes(space.pinned, &mut order);
            self.push_nodes(space.today, &mut order);
        }
        let mut rows: Vec<(NodeId, NodeId)> = Vec::new();
        for id in order.into_iter().filter(|id| ids.contains(id)) {
            let row = if self.is_tab(id) { self.row_of(id) } else { id };
            if !self
                .ancestors(row)
                .any(|ancestor| rows.iter().any(|&(_, seen)| seen == ancestor))
            {
                rows.push((id, row));
            }
        }
        rows
    }

    /// The tabs inside a folder, those of the folders it holds included, in the sidebar's order.
    pub fn folder_tabs(&self, folder: NodeId) -> Result<Vec<NodeId>, Error> {
        match self.nodes.get(&folder).map(|n| &n.kind) {
            None => return Err(Error::UnknownNode),
            Some(NodeKind::Folder { .. }) => {}
            Some(_) => return Err(Error::NotAFolder),
        }
        let mut tabs = Vec::new();
        let mut pending = vec![folder];
        while let Some(id) = pending.pop() {
            let node = &self.nodes[&id];
            if self.is_tab(id) {
                tabs.push(id);
            }
            pending.extend(node.children.iter().rev());
        }
        Ok(tabs)
    }

    /// Favorites and pinned tabs stay when closed: closing one deselects it in `space`, takes it
    /// out of its split, if any, and back to its saved url, if any. Returns the tab to show instead: the tab it was opened
    /// from if still open, else the Space's last "Today" tab, rather than a neighbor it stays with.
    pub fn close_in_place(&mut self, space: SpaceId, tab: NodeId) -> Result<Option<NodeId>, Error> {
        self.space(space)?;
        let opener = self.open_opener(tab);
        self.separate(tab)?;
        let space = self.spaces.iter_mut().find(|s| s.id == space);
        let space = space.ok_or(Error::UnknownSpace)?;
        if space.selected == Some(tab) {
            space.selected = None;
        }
        let today = space.today;
        // Like Arc's, it keeps its title until its page shows again.
        if let Some(tab) = self.tab_mut(tab)
            && let Some(saved_url) = &tab.saved_url
        {
            tab.url = saved_url.clone();
        }
        let today = &self.nodes[&today].children;
        Ok(opener.or_else(|| today.iter().rev().copied().find(|&id| self.is_tab(id))))
    }

    /// Removes everything among a Space's "Today" tabs, folders and splits included, and returns
    /// the tabs removed, in the order the sidebar shows them, so they may be reopened.
    pub fn clear_today(&mut self, space: SpaceId) -> Result<Vec<Tab>, Error> {
        let today = self.space(space)?.today;
        let rows = self.nodes[&today].children.clone();
        self.remove_rows(&rows)
    }

    /// Notes that a tab showed at `now`, in milliseconds since the Unix epoch.
    pub fn touch(&mut self, tab: NodeId, now: u64) {
        if let Some(tab) = self.tab_mut(tab) {
            tab.last_shown = Some(now);
        }
    }

    /// Archives the "Today" tabs left unshown longer than their profile allows, at `now`: the
    /// tab a Space shows stays, and so do folders and splits. A tab never shown since it was
    /// opened or loaded counts from now. Returns how many were archived.
    pub fn archive_due(&mut self, now: u64) -> usize {
        let mut due = Vec::new();
        let mut unseen = Vec::new();
        for space in &self.spaces {
            let profile = self.profiles.iter().find(|p| p.id == space.profile);
            let Some(delay) = profile.and_then(|p| p.archive_after.millis()) else {
                continue;
            };
            for &row in &self.nodes[&space.today].children {
                let NodeKind::Tab(tab) = &self.nodes[&row].kind else {
                    continue;
                };
                match tab.last_shown {
                    _ if space.selected == Some(row) => {}
                    None => unseen.push(row),
                    Some(shown) if now.saturating_sub(shown) >= delay => due.push((space.id, row)),
                    Some(_) => {}
                }
            }
        }
        for tab in unseen {
            self.touch(tab, now);
        }
        for &(space, row) in &due {
            let Some(tab) = self.tab_mut(row).map(|tab| tab.clone()) else {
                continue;
            };
            if self.remove(row).is_ok() {
                self.archive.insert(
                    0,
                    Archived {
                        tab,
                        space,
                        archived_at: now,
                        manual: false,
                    },
                );
            }
        }
        self.archive.truncate(ARCHIVE_SIZE);
        due.len()
    }

    /// Archives a tab the user closed, from `space`, at `now`, like Arc's: it can be restored.
    pub fn archive_closed(&mut self, tab: Tab, space: SpaceId, now: u64) {
        let archived = Archived {
            tab,
            space,
            archived_at: now,
            manual: true,
        };
        self.archive.insert(0, archived);
        self.archive.truncate(ARCHIVE_SIZE);
    }

    /// The tabs archived, the most recent first.
    pub fn archive(&self) -> &[Archived] {
        &self.archive
    }

    /// Adds tabs archived elsewhere, like in Arc, keeping the most recent first.
    pub fn add_archived(&mut self, items: Vec<Archived>) {
        self.archive.extend(items);
        self.archive
            .sort_by_key(|archived| std::cmp::Reverse(archived.archived_at));
        self.archive.truncate(ARCHIVE_SIZE);
    }

    /// Opens the archived tab at `index` again at the end of its Space's "Today" tabs, or of the
    /// displayed Space's when its own is gone, as shown at `now`. Returns its Space and its id.
    pub fn restore(&mut self, index: usize, now: u64) -> Result<(SpaceId, NodeId), Error> {
        if index >= self.archive.len() {
            return Err(Error::UnknownNode);
        }
        let archived = self.archive.remove(index);
        let space = match self.space(archived.space) {
            Ok(space) => space.id,
            Err(_) => self.displayed().id,
        };
        let today = self.space(space)?.today;
        let tab = Tab {
            last_shown: Some(now),
            opener: None,
            ..archived.tab
        };
        Ok((space, self.insert(Some(today), NodeKind::Tab(tab))))
    }

    /// Changes how long a profile's "Today" tabs stay unshown before they are archived.
    pub fn set_archive_after(&mut self, id: ProfileId, after: ArchiveAfter) -> Result<(), Error> {
        self.profile_mut(id)?.archive_after = after;
        Ok(())
    }

    pub fn set_download_location(
        &mut self,
        id: ProfileId,
        location: DownloadLocation,
    ) -> Result<(), Error> {
        self.profile_mut(id)?.download_location = location;
        Ok(())
    }

    /// Removes the rows after `tab`'s among its parent's, as `clear_today` removes them.
    pub fn remove_below(&mut self, tab: NodeId) -> Result<Vec<Tab>, Error> {
        let (_, below) = self.rows_around(tab)?;
        self.remove_rows(&below)
    }

    /// Removes the rows before `tab`'s among its parent's, as `clear_today` removes them.
    pub fn remove_above(&mut self, tab: NodeId) -> Result<Vec<Tab>, Error> {
        let (above, _) = self.rows_around(tab)?;
        self.remove_rows(&above)
    }

    /// Removes every row but `tab`'s among its parent's, as `clear_today` removes them.
    pub fn remove_others(&mut self, tab: NodeId) -> Result<Vec<Tab>, Error> {
        let (above, below) = self.rows_around(tab)?;
        self.remove_rows(&[above, below].concat())
    }

    /// The rows before `tab`'s among its parent's, and those after it.
    fn rows_around(&self, tab: NodeId) -> Result<(Vec<NodeId>, Vec<NodeId>), Error> {
        self.check_tab(tab)?;
        let row = self.row_of(tab);
        let siblings = &self.nodes[&self.movable(row)?].children;
        let index = siblings.iter().position(|&id| id == row);
        let (above, below) = siblings.split_at(index.expect("a child of its parent"));
        Ok((above.to_vec(), below[1..].to_vec()))
    }

    /// Removes a split with its tabs, as `clear_today` removes rows.
    pub fn remove_split(&mut self, split: NodeId) -> Result<Vec<Tab>, Error> {
        self.split_children(split)?;
        self.remove_rows(&[split])
    }

    /// Takes every tab out of a split, as rows in its place, in its order.
    pub fn separate_all(&mut self, split: NodeId) -> Result<(), Error> {
        for tab in self.split_children(split)?.into_iter().rev() {
            self.separate(tab)?;
        }
        Ok(())
    }

    /// Removes a folder with what it holds, as `clear_today` removes rows.
    pub fn remove_folder(&mut self, folder: NodeId) -> Result<Vec<Tab>, Error> {
        self.folder_mut(folder)?;
        self.remove_rows(&[folder])
    }

    /// Makes a folder a Space of its own, named after it, in its Space's profile, and displays
    /// it: what the folder held becomes the new Space's pinned tabs, the tab selected among them
    /// its selected one.
    pub fn folder_to_space(&mut self, folder: NodeId) -> Result<SpaceId, Error> {
        let title = self.folder_mut(folder)?.0.clone();
        let from = self.space_of(folder).ok_or(Error::UnknownNode)?;
        let profile = self.space(from)?.profile;
        let space = self.create_space(&title, profile)?;
        let pinned = self.space(space)?.pinned;
        for id in self.nodes[&folder].children.clone() {
            self.move_node(id, pinned, usize::MAX)?;
        }
        let selected = self.space(from)?.selected;
        if selected.is_some_and(|tab| self.space_of(tab) == Some(space)) {
            self.space_mut(from)?.selected = None;
            self.space_mut(space)?.selected = selected;
        }
        self.remove(folder)?;
        Ok(space)
    }

    /// Copies a tab, a folder with what it holds, or a tab's split, right after it, and returns
    /// the copy. A tab of a split is copied alone, after its split.
    pub fn duplicate_below(&mut self, id: NodeId) -> Result<NodeId, Error> {
        let row = if self.is_tab(id) { self.row_of(id) } else { id };
        let parent = self.movable(row)?;
        if self.is_tab(id) {
            self.check_room(parent)?;
        }
        let copy = self.copy_into(id, parent);
        let children = self.children_mut(parent);
        children.pop();
        let index = children.iter().position(|&child| child == row);
        children.insert(index.expect("a child of its parent") + 1, copy);
        Ok(copy)
    }

    /// Adds a copy of a node and what it holds at the end of `parent`, its tabs opened from none.
    fn copy_into(&mut self, id: NodeId, parent: NodeId) -> NodeId {
        let mut kind = self.nodes[&id].kind.clone();
        if let NodeKind::Tab(tab) = &mut kind {
            tab.opener = None;
        }
        let copy = self.insert(Some(parent), kind);
        for child in self.nodes[&id].children.clone() {
            self.copy_into(child, copy);
        }
        copy
    }

    /// Removes rows with what they hold, and returns their tabs, in the order the sidebar shows
    /// them, so they may be reopened.
    fn remove_rows(&mut self, rows: &[NodeId]) -> Result<Vec<Tab>, Error> {
        let mut tabs = Vec::new();
        for &row in rows {
            if self.is_tab(row) {
                tabs.push(row);
            } else {
                self.push_tabs(row, &mut tabs);
            }
        }
        let removed = tabs
            .iter()
            .filter_map(|&id| match &self.nodes[&id].kind {
                NodeKind::Tab(tab) => Some(tab.clone()),
                _ => None,
            })
            .collect();
        for &row in rows {
            self.remove(row)?;
        }
        Ok(removed)
    }

    /// Removes a tab, a folder or a split with everything it contains; the other tab of a split
    /// left alone takes the split's place. A result removed from a GitHub folder stays out of it.
    pub fn remove(&mut self, id: NodeId) -> Result<(), Error> {
        let parent = self.movable(id)?;
        // Like Arc's, the user deleting one does not want them added on their own.
        if self.github_folder(id).is_some() {
            self.github_on_pull_request_off = true;
        }
        if let Some(url) = self.result_url(id)
            && let Some(github) = self.github_folder_mut(parent)
        {
            github.hidden.insert(url);
        }
        self.drop_node(id)
    }

    fn drop_node(&mut self, id: NodeId) -> Result<(), Error> {
        let parent = self.movable(id)?;
        self.children_mut(parent).retain(|child| *child != id);
        self.dissolve(parent);
        if let Some(layout) = self.splits.get_mut(&parent) {
            layout.factors.remove(&id);
        }
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let node = self.nodes.remove(&id).expect("children are known nodes");
            self.splits.remove(&id);
            pending.extend(node.children);
        }
        self.deselect_removed();
        Ok(())
    }

    /// Forgets the selections of tabs removed, in every Space.
    fn deselect_removed(&mut self) {
        for space in &mut self.spaces {
            if space
                .selected
                .is_some_and(|tab| !self.nodes.contains_key(&tab))
            {
                space.selected = None;
            }
        }
    }

    /// Moves `id` from `from` to `index` among `to`'s children, saving or forgetting the urls of
    /// the tabs that become pinned or stop being pinned.
    fn place(&mut self, id: NodeId, from: NodeId, to: NodeId, index: usize) {
        let was_pinned = self.is_pinned(id);
        self.children_mut(from).retain(|child| *child != id);
        if let Some(layout) = self.splits.get_mut(&from) {
            layout.factors.remove(&id);
        }
        let children = self.children_mut(to);
        children.insert(index.min(children.len()), id);
        self.nodes.get_mut(&id).expect("a known node").parent = Some(to);
        self.show_favorites_hint(to);
        self.dissolve(from);
        let pinned = self.is_pinned(id);
        if pinned != was_pinned {
            self.save_urls(id, pinned);
        }
    }

    /// Moves a tab out of its split, as a row right after it; the split then dissolves, its
    /// other tab staying as a row in its place. A tab in no split stays where it is.
    pub fn separate(&mut self, tab: NodeId) -> Result<(), Error> {
        self.check_tab(tab)?;
        let split = self.row_of(tab);
        if split == tab {
            return Ok(());
        }
        let parent = self.nodes[&split].parent.expect("a split has a parent");
        let index = self.nodes[&parent]
            .children
            .iter()
            .position(|&id| id == split);
        self.place(
            tab,
            split,
            parent,
            index.expect("a child of its parent") + 1,
        );
        Ok(())
    }

    /// Replaces a split holding fewer than two tabs by the tab it has left, if any.
    fn dissolve(&mut self, split: NodeId) {
        if !self.is_split(split) || self.nodes[&split].children.len() > 1 {
            return;
        }
        let node = self.nodes.remove(&split).expect("a known split");
        self.splits.remove(&split);
        let parent = node.parent.expect("a split has a parent");
        for &child in &node.children {
            self.nodes.get_mut(&child).expect("a known tab").parent = Some(parent);
        }
        let siblings = self.children_mut(parent);
        let index = siblings.iter().position(|&id| id == split);
        let index = index.expect("a child of its parent");
        siblings.splice(index..=index, node.children);
    }

    /// Refuses a tab more into favorites already full.
    fn check_room(&self, parent: NodeId) -> Result<(), Error> {
        let favorites = self.profiles.iter().any(|p| p.favorites == parent);
        if favorites && self.nodes[&parent].children.len() >= MAX_FAVORITES {
            return Err(Error::FavoritesFull);
        }
        Ok(())
    }

    /// A favorite added to a profile brings back its hint for when its favorites are empty again.
    fn show_favorites_hint(&mut self, parent: NodeId) {
        if let Some(profile) = self.profiles.iter_mut().find(|p| p.favorites == parent) {
            profile.favorites_hint_hidden = false;
        }
    }

    /// Whether the user's edits tell `self` and `other` apart (crate::undo): the same profiles,
    /// Spaces, rows, splits and archive, whatever each shows (`view`), a tab's page did since,
    /// and the links routing, which Settings changes.
    pub(crate) fn same_edits(&self, other: &Self) -> bool {
        self.lasting() == other.lasting() && self.edits_only() == other.edits_only()
    }

    /// What no undo takes back (crate::undo): its profiles, whose web data goes with them, and
    /// the Spaces of blank windows, which go with their window.
    pub(crate) fn lasting(&self) -> (Vec<ProfileId>, Vec<SpaceId>) {
        let profiles = self.profiles.iter().map(|p| p.id).collect();
        let standalone = self.spaces.iter().filter(|s| s.standalone);
        (profiles, standalone.map(|s| s.id).collect())
    }

    /// Deletes the displayed Space if it is one not named yet, its form closing with its window.
    pub fn drop_draft(&mut self) {
        if let Some(draft) = self.draft.filter(|&draft| self.displayed().id == draft) {
            self.draft = None;
            let _ = self.delete_space(draft);
        }
    }

    /// Whether a Space's form is open (`create_draft_space`).
    pub(crate) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    /// Itself without what `same_edits` leaves out.
    fn edits_only(&self) -> Self {
        let mut sidebar = self.clone();
        sidebar.profiles.clear();
        sidebar.displayed = None;
        sidebar.next_id = 0;
        sidebar.url_routing = UrlRouting::default();
        for space in &mut sidebar.spaces {
            (space.selected, space.collapsed) = (None, false);
        }
        for node in sidebar.nodes.values_mut() {
            match &mut node.kind {
                NodeKind::Folder { expanded, .. } => *expanded = true,
                NodeKind::Tab(tab) => tab.forget_page(),
                NodeKind::Container | NodeKind::Split => {}
            }
        }
        sidebar
    }

    /// Itself, an earlier or later state of `current`, back over `current` (crate::undo): showing
    /// what it showed, but keeping from `current` what `same_edits` leaves out, the links routing
    /// too unless it changed since `from`, the state `current` replaces.
    pub(crate) fn back_over(&self, from: &Self, current: &Self) -> Self {
        let mut sidebar = self.clone();
        sidebar.profiles = current.profiles.clone();
        sidebar.next_id = self.next_id.max(current.next_id);
        if current.url_routing != from.url_routing {
            sidebar.url_routing = current.url_routing.clone();
        }
        for space in &mut sidebar.spaces {
            if let Ok(now) = current.space(space.id) {
                space.collapsed = now.collapsed;
            }
        }
        for (id, node) in &mut sidebar.nodes {
            if let (NodeKind::Tab(tab), Some(NodeKind::Tab(now))) =
                (&mut node.kind, current.nodes.get(id).map(|n| &n.kind))
            {
                let name = (tab.saved_url.take(), tab.name.take());
                *tab = now.clone();
                (tab.saved_url, tab.name) = name;
            }
        }
        let mut view = self.view();
        view.collapsed = current.view().collapsed;
        sidebar.set_view(&view);
        sidebar
    }

    fn is_split(&self, id: NodeId) -> bool {
        matches!(self.nodes.get(&id).map(|n| &n.kind), Some(NodeKind::Split))
    }

    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    fn insert(&mut self, parent: Option<NodeId>, kind: NodeKind) -> NodeId {
        let id = NodeId(self.next_id());
        self.nodes.insert(
            id,
            Node {
                id,
                parent,
                children: Vec::new(),
                kind,
            },
        );
        if let Some(parent) = parent {
            self.children_mut(parent).push(id);
        }
        id
    }

    /// Saves the url of every tab in `id`, or forgets it.
    fn save_urls(&mut self, id: NodeId, save: bool) {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            let node = self.nodes.get_mut(&id).expect("children are known nodes");
            if let NodeKind::Tab(tab) = &mut node.kind {
                tab.saved_url = save.then(|| tab.url.clone());
            }
            pending.extend(node.children.iter().copied());
        }
    }

    /// Appends every node inside `parent`, each before what it holds.
    fn push_nodes(&self, parent: NodeId, nodes: &mut Vec<NodeId>) {
        for &id in &self.nodes[&parent].children {
            nodes.push(id);
            self.push_nodes(id, nodes);
        }
    }

    /// Appends every tab inside `parent`, collapsed folders included, depth first.
    fn push_tabs(&self, parent: NodeId, tabs: &mut Vec<NodeId>) {
        for &id in &self.nodes[&parent].children {
            match &self.nodes[&id].kind {
                NodeKind::Tab(_) => tabs.push(id),
                _ => self.push_tabs(id, tabs),
            }
        }
    }

    /// Appends the tabs inside `parent` the sidebar shows, depth first.
    fn push_visible_tabs(&self, parent: NodeId, tabs: &mut Vec<NodeId>) {
        for &id in &self.nodes[&parent].children {
            match &self.nodes[&id].kind {
                NodeKind::Tab(_) => tabs.push(id),
                NodeKind::Folder { expanded: true, .. } | NodeKind::Split => {
                    self.push_visible_tabs(id, tabs)
                }
                _ => {}
            }
        }
    }

    /// The sidebar's items under `parent` as ⌘1 to ⌘9 count them: each tab, a split by its first
    /// tab, and the items of an expanded folder.
    fn push_items(&self, parent: NodeId, items: &mut Vec<NodeId>) {
        for &id in &self.nodes[&parent].children {
            match &self.nodes[&id].kind {
                NodeKind::Tab(_) => items.push(id),
                NodeKind::Split => items.extend(self.nodes[&id].children.first()),
                NodeKind::Folder { expanded: true, .. } => self.push_items(id, items),
                _ => {}
            }
        }
    }

    /// The tab `tab` was opened from, if it is still open.
    fn open_opener(&self, tab: NodeId) -> Option<NodeId> {
        match &self.nodes.get(&tab)?.kind {
            NodeKind::Tab(Tab { opener, .. }) => opener.filter(|&id| self.is_tab(id)),
            _ => None,
        }
    }

    fn folder_mut(&mut self, id: NodeId) -> Result<(&mut String, &mut bool), Error> {
        match &mut self.nodes.get_mut(&id).ok_or(Error::UnknownNode)?.kind {
            NodeKind::Folder {
                title, expanded, ..
            } => Ok((title, expanded)),
            _ => Err(Error::NotAFolder),
        }
    }

    fn check_tab(&self, id: NodeId) -> Result<(), Error> {
        match self.nodes.get(&id).map(|n| &n.kind) {
            None => Err(Error::UnknownNode),
            Some(NodeKind::Tab(_)) => Ok(()),
            Some(_) => Err(Error::NotATab),
        }
    }

    fn is_tab(&self, id: NodeId) -> bool {
        matches!(self.nodes.get(&id).map(|n| &n.kind), Some(NodeKind::Tab(_)))
    }

    fn profile_mut(&mut self, id: ProfileId) -> Result<&mut Profile, Error> {
        self.profiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(Error::UnknownProfile)
    }

    fn space_mut(&mut self, id: SpaceId) -> Result<&mut Space, Error> {
        self.spaces
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or(Error::UnknownSpace)
    }

    fn space(&self, id: SpaceId) -> Result<&Space, Error> {
        self.spaces
            .iter()
            .find(|s| s.id == id)
            .ok_or(Error::UnknownSpace)
    }

    fn check_container(&self, id: NodeId) -> Result<(), Error> {
        match self.nodes.get(&id).map(|n| &n.kind) {
            None => Err(Error::UnknownNode),
            Some(NodeKind::Tab(_) | NodeKind::Split) => Err(Error::NotAContainer),
            // Its search alone fills it.
            Some(NodeKind::Folder {
                github: Some(_), ..
            }) => Err(Error::NotAContainer),
            Some(_) => Ok(()),
        }
    }

    /// The parent of a node that may be moved or removed: any node but a root container.
    fn movable(&self, id: NodeId) -> Result<NodeId, Error> {
        self.nodes
            .get(&id)
            .ok_or(Error::UnknownNode)?
            .parent
            .ok_or(Error::RootNode)
    }

    /// `id` itself, then its parent, up to the root.
    fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |id| self.nodes.get(id).and_then(|n| n.parent))
    }

    fn children_mut(&mut self, id: NodeId) -> &mut Vec<NodeId> {
        &mut self
            .nodes
            .get_mut(&id)
            .expect("callers check the node exists")
            .children
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(sidebar: &Sidebar) -> Space {
        sidebar.spaces()[0].clone()
    }

    /// A node's children, checking first the tree the test changed still holds together.
    fn children(sidebar: &Sidebar, id: NodeId) -> Vec<NodeId> {
        sidebar.check_invariants().unwrap();
        sidebar.node(id).unwrap().children.clone()
    }

    #[test]
    fn a_tab_removed_goes_back_to_its_place() {
        let mut sidebar = Sidebar::default();
        let space = home(&sidebar);
        let a = sidebar.open_tab(space.id, "https://a.test/").unwrap();
        let b = sidebar.open_tab(space.id, "https://b.test/").unwrap();
        let (parent, index) = sidebar.place_of(a).unwrap();
        assert_eq!((parent, index), (space.today, 0));
        sidebar.remove(a).unwrap();
        let again = sidebar
            .add_tab_at(parent, index, "https://a.test/", "A")
            .unwrap();
        assert_eq!(children(&sidebar, space.today), vec![again, b]);
        // Past the end, it goes last.
        let c = sidebar
            .add_tab_at(parent, 9, "https://c.test/", "C")
            .unwrap();
        assert_eq!(children(&sidebar, space.today), vec![again, b, c]);
        // A tab in a split has no place of its own.
        sidebar.split(c, b).unwrap();
        assert_eq!(sidebar.place_of(c), None);
    }

    #[test]
    fn random_operations_keep_the_tree_whole_through_a_save() {
        let mut sidebar = Sidebar::default();
        // A linear congruential generator: the same operations at every run.
        let mut seed: u64 = 42;
        let mut next = move |bound: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % bound.max(1)
        };
        for step in 0..2000 {
            let mut nodes: Vec<_> = sidebar.nodes.keys().copied().collect();
            nodes.sort_by_key(|id| id.0);
            let spaces: Vec<_> = sidebar.spaces.iter().map(|s| s.id).collect();
            let node = nodes[next(nodes.len())];
            let other = nodes[next(nodes.len())];
            let space = spaces[next(spaces.len())];
            let index = next(4);
            // Refused operations are part of the test: they must leave the tree whole too.
            let _ = match next(16) {
                0..=2 => sidebar.open_tab(space, "https://a.test/").map(drop),
                3 => sidebar.add_tab(node, "https://b.test/", "B").map(drop),
                4 => sidebar.add_folder(node, "Folder").map(drop),
                5 => sidebar.move_node(node, other, index),
                6 => sidebar.split_beside(node, other, index == 0).map(drop),
                7 => sidebar.separate(node),
                8 => sidebar.remove(node),
                9 => sidebar.toggle_pin(space, node),
                10 => sidebar.move_to_space(node, space),
                11 => sidebar.duplicate_below(node).map(drop),
                12 => sidebar.select(space, node),
                13 => sidebar.close_in_place(space, node).map(drop),
                14 => sidebar.remove_folder(node).map(drop),
                15 if index < 2 => sidebar.delete_space(space).map(drop),
                _ => sidebar.add_space("Space", home(&sidebar).profile).map(drop),
            };
            if let Err(problem) = sidebar.check_invariants() {
                panic!("step {step}: {problem}");
            }
        }
        let json = serde_json::to_string(&sidebar.saved()).unwrap();
        let loaded: Sidebar = serde_json::from_str(&json).unwrap();
        loaded.check_invariants().unwrap();
        assert_eq!(loaded, sidebar);
    }

    #[test]
    fn duplicates_a_tab_a_folder_or_a_tab_of_a_split_right_after_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let a = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        let b = sidebar.open_tab(home.id, "https://b.test/").unwrap();
        let copy = sidebar.duplicate_below(a).unwrap();
        assert_eq!(children(&sidebar, home.today), [a, copy, b]);
        let NodeKind::Tab(tab) = &sidebar.node(copy).unwrap().kind else {
            panic!("a tab");
        };
        assert_eq!((tab.url.as_str(), tab.opener), ("https://a.test/", None));
        // A folder is copied with what it holds.
        let folder = sidebar.add_folder(home.pinned, "Work").unwrap();
        let inner = sidebar.add_tab(folder, "https://w.test/", "W").unwrap();
        let folder_copy = sidebar.duplicate_below(folder).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [folder, folder_copy]);
        let copied = children(&sidebar, folder_copy);
        assert_eq!(copied.len(), 1);
        assert_ne!(copied[0], inner);
        assert_eq!(sidebar.folder_tabs(folder_copy).unwrap(), copied);
        // A tab of a split is copied alone, after the split.
        let split = sidebar.split(b, copy).unwrap();
        let alone = sidebar.duplicate_below(b).unwrap();
        assert_eq!(children(&sidebar, home.today), [a, split, alone]);
        assert_eq!(sidebar.duplicate_below(home.today), Err(Error::RootNode));
    }

    #[test]
    fn full_favorites_take_no_copy() {
        let mut sidebar = Sidebar::default();
        let favorites = sidebar.profiles()[0].favorites;
        let mut last = None;
        for i in 0..MAX_FAVORITES {
            last = Some(
                sidebar
                    .add_tab(favorites, &format!("https://{i}.test/"), "")
                    .unwrap(),
            );
        }
        assert_eq!(
            sidebar.duplicate_below(last.unwrap()),
            Err(Error::FavoritesFull)
        );
    }

    #[test]
    fn removes_the_rows_below_a_tab_and_returns_their_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let a = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        let b = sidebar.open_tab(home.id, "https://b.test/").unwrap();
        let folder = sidebar.add_folder(home.today, "Below").unwrap();
        sidebar.add_tab(folder, "https://c.test/", "C").unwrap();
        let removed = sidebar.remove_below(a).unwrap();
        let urls: Vec<_> = removed.iter().map(|tab| tab.url.as_str()).collect();
        assert_eq!(urls, ["https://b.test/", "https://c.test/"]);
        assert_eq!(children(&sidebar, home.today), [a]);
        assert!(sidebar.node(b).is_none());
        assert_eq!(sidebar.remove_below(a).unwrap(), []);
        assert_eq!(sidebar.remove_below(folder), Err(Error::UnknownNode));
    }

    #[test]
    fn removes_the_rows_above_a_tab_or_around_it_and_returns_their_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.today, "Above").unwrap();
        sidebar.add_tab(folder, "https://a.test/", "A").unwrap();
        let b = sidebar.open_tab(home.id, "https://b.test/").unwrap();
        let c = sidebar.open_tab(home.id, "https://c.test/").unwrap();
        let d = sidebar.open_tab(home.id, "https://d.test/").unwrap();
        let urls = |removed: Vec<Tab>| removed.into_iter().map(|tab| tab.url).collect::<Vec<_>>();
        assert_eq!(
            urls(sidebar.remove_above(c).unwrap()),
            ["https://a.test/", "https://b.test/"]
        );
        assert_eq!(children(&sidebar, home.today), [c, d]);
        assert_eq!(sidebar.remove_above(c).unwrap(), []);
        let e = sidebar.open_tab(home.id, "https://e.test/").unwrap();
        assert_eq!(
            urls(sidebar.remove_others(d).unwrap()),
            ["https://c.test/", "https://e.test/"]
        );
        assert_eq!(children(&sidebar, home.today), [d]);
        assert!(sidebar.node(b).is_none() && sidebar.node(e).is_none());
        assert_eq!(sidebar.remove_others(d).unwrap(), []);
        assert_eq!(sidebar.remove_others(folder), Err(Error::UnknownNode));
    }

    #[test]
    fn removes_a_folder_and_returns_its_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Work").unwrap();
        let tab = sidebar.add_tab(folder, "https://w.test/", "W").unwrap();
        sidebar.select(home.id, tab).unwrap();
        let removed = sidebar.remove_folder(folder).unwrap();
        assert_eq!(removed.len(), 1);
        assert!(children(&sidebar, home.pinned).is_empty());
        assert_eq!(sidebar.displayed().selected, None);
        let today = sidebar.open_tab(home.id, "https://t.test/").unwrap();
        assert_eq!(sidebar.remove_folder(today), Err(Error::NotAFolder));
    }

    fn item(url: &str) -> Item {
        Item {
            url: url.to_string(),
            title: url.to_string(),
            status: None,
        }
    }

    #[test]
    fn fills_a_github_folder_with_its_results_keeping_open_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        assert_eq!(
            sidebar.github_folders(),
            [(folder, github::LISTS.iter().collect())]
        );
        assert_eq!(sidebar.github_folder(folder).unwrap().fetched, None);
        let (a, b, c) = (
            item("https://a.test/1"),
            item("https://b.test/2"),
            item("https://c.test/3"),
        );
        assert_eq!(
            sidebar.fill_github_folder(folder, &[a.clone(), b.clone()], &[], 0),
            Ok(true)
        );
        let [first, second] = children(&sidebar, folder)[..] else {
            panic!("two tabs")
        };
        assert!(sidebar.is_pinned(first));
        // The page of a result still found stays, even once it went elsewhere.
        sidebar.select(home.id, second).unwrap();
        sidebar.tab_mut(second).unwrap().url = "https://b.test/2/files".to_string();
        assert_eq!(
            sidebar.fill_github_folder(folder, &[b.clone(), a.clone()], &[], 0),
            Ok(true)
        );
        assert_eq!(children(&sidebar, folder), [second, first]);
        assert_eq!(
            sidebar.fill_github_folder(folder, &[b.clone(), a], &[], 0),
            Ok(false)
        );
        assert_eq!(
            sidebar.fill_github_folder(folder, &[c.clone(), b], &[], 0),
            Ok(true)
        );
        let filled = children(&sidebar, folder);
        assert_eq!(filled[1], second);
        assert!(sidebar.node(first).is_none());
        // Gone from the results, the tab shown stays last until another one shows.
        assert_eq!(
            sidebar.fill_github_folder(folder, std::slice::from_ref(&c), &[], 0),
            Ok(false)
        );
        assert_eq!(children(&sidebar, folder), [filled[0], second]);
        sidebar.select(home.id, filled[0]).unwrap();
        assert_eq!(sidebar.fill_github_folder(folder, &[c], &[], 0), Ok(true));
        assert_eq!(children(&sidebar, folder), [filled[0]]);
        // Its rows tell what its results say.
        let merged = Item {
            status: Some("Merged".into()),
            ..item("https://c.test/3")
        };
        assert_eq!(
            sidebar.fill_github_folder(folder, &[merged], &[], 0),
            Ok(true)
        );
        assert_eq!(sidebar.github_status(filled[0]), Some("Merged"));
        // The results after its first ones are new until shown.
        let merged = Item {
            status: Some("Merged".into()),
            ..item("https://c.test/3")
        };
        sidebar
            .fill_github_folder(folder, &[merged, item("https://d.test/4")], &[], 0)
            .unwrap();
        let new = children(&sidebar, folder)[1];
        assert!(sidebar.github_unseen(new));
        assert!(!sidebar.github_unseen(filled[0]));
        sidebar.select(home.id, new).unwrap();
        assert!(!sidebar.github_unseen(new));
        sidebar.check_invariants().unwrap();
    }

    #[test]
    fn keeps_a_pull_request_merged_only_if_its_github_folder_showed_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        let merged = |url| Item {
            status: Some("Merged".into()),
            ..item(url)
        };
        let (a, b) = (
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/2",
        );
        sidebar
            .fill_github_folder(folder, &[item(a), merged(b)], &[], 0)
            .unwrap();
        assert_eq!(children(&sidebar, folder).len(), 1);
        sidebar
            .fill_github_folder(folder, &[merged(a), merged(b)], &[], 0)
            .unwrap();
        let [tab] = children(&sidebar, folder)[..] else {
            panic!("one tab")
        };
        assert_eq!(sidebar.github_status(tab), Some("Merged"));
    }

    #[test]
    fn notes_how_a_github_folders_last_update_went() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        let results = [item("https://a.test/1")];
        sidebar
            .fill_github_folder(folder, &results, &[], 5)
            .unwrap();
        assert_eq!(sidebar.fail_github_folder(folder), Ok(true));
        assert_eq!(sidebar.fail_github_folder(folder), Ok(false));
        let github = sidebar.github_folder(folder).unwrap();
        assert!(github.failed && github.fetched == Some(5));
        // A failure leaves its results; an update that works tells it.
        assert_eq!(children(&sidebar, folder).len(), 1);
        let sso = ["acme".to_string()];
        assert_eq!(
            sidebar.fill_github_folder(folder, &results, &sso, 9),
            Ok(true)
        );
        let github = sidebar.github_folder(folder).unwrap();
        assert!(!github.failed && github.fetched == Some(9));
        assert!(github.sso.contains("acme"));
        assert_eq!(
            sidebar.fill_github_folder(folder, &results, &[], 9),
            Ok(true)
        );
    }

    #[test]
    fn keeps_a_result_removed_by_hand_out_of_its_github_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        let (a, b) = (item("https://a.test/1"), item("https://b.test/2"));
        sidebar
            .fill_github_folder(folder, &[a.clone(), b.clone()], &[], 0)
            .unwrap();
        let [first, _] = children(&sidebar, folder)[..] else {
            panic!("two tabs")
        };
        sidebar.remove(first).unwrap();
        assert_eq!(
            sidebar.fill_github_folder(folder, &[a.clone(), b.clone()], &[], 0),
            Ok(false)
        );
        assert_eq!(children(&sidebar, folder).len(), 1);
        // Gone from the results, a tab is not hidden for it.
        sidebar.fill_github_folder(folder, &[a], &[], 0).unwrap();
        assert_eq!(sidebar.fill_github_folder(folder, &[b], &[], 0), Ok(true));
        assert_eq!(children(&sidebar, folder).len(), 1);
    }

    #[test]
    fn hides_a_repository_from_its_github_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        let results = [
            item("https://github.com/o/a/pull/1"),
            item("https://github.com/o/b/pull/2"),
        ];
        sidebar
            .fill_github_folder(folder, &results, &[], 0)
            .unwrap();
        assert_eq!(
            sidebar.github_repositories(folder),
            [("o/a".to_string(), true), ("o/b".to_string(), true)]
        );
        sidebar.toggle_github_repository(folder, "o/a").unwrap();
        assert_eq!(children(&sidebar, folder).len(), 1);
        assert_eq!(
            sidebar.fill_github_folder(folder, &results, &[], 0),
            Ok(false)
        );
        assert_eq!(
            sidebar.github_repositories(folder),
            [("o/a".to_string(), false), ("o/b".to_string(), true)]
        );
        sidebar.toggle_github_repository(folder, "o/a").unwrap();
        assert_eq!(
            sidebar.fill_github_folder(folder, &results, &[], 0),
            Ok(true)
        );
        assert_eq!(children(&sidebar, folder).len(), 2);
        sidebar.check_invariants().unwrap();
    }

    #[test]
    fn opening_a_pull_request_wants_a_github_folder_until_one_is_deleted() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar
            .open_tab(home.id, "https://github.com/o/r/pull/1")
            .unwrap();
        assert_eq!(sidebar.github_folder_wanted(tab), Some(home.pinned));
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        assert_eq!(sidebar.github_folder_wanted(tab), None);
        sidebar.remove(folder).unwrap();
        assert!(!sidebar.github_on_pull_request());
        assert_eq!(sidebar.github_folder_wanted(tab), None);
        sidebar.set_github_on_pull_request(true);
        assert_eq!(sidebar.github_folder_wanted(tab), Some(home.pinned));
    }

    #[test]
    fn fills_a_github_folder_alone() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_github_folder(home.pinned).unwrap();
        let tab = sidebar
            .add_tab(home.pinned, "https://t.test/", "T")
            .unwrap();
        assert_eq!(sidebar.move_node(tab, folder, 0), Err(Error::NotAContainer));
        assert_eq!(sidebar.add_folder(folder, "F"), Err(Error::NotAContainer));
        let plain = sidebar.add_folder(home.pinned, "Plain").unwrap();
        assert_eq!(
            sidebar.fill_github_folder(plain, &[item("https://a.test/")], &[], 0),
            Err(Error::NotAFolder)
        );
        // Saved and read back, it keeps its lists, which it shows together.
        sidebar.toggle_github_list(folder, "review").unwrap();
        let json = serde_json::to_string(&sidebar).unwrap();
        let mut read: Sidebar = serde_json::from_str(&json).unwrap();
        let keys = |sidebar: &Sidebar| -> Vec<_> {
            sidebar.github_folders()[0]
                .1
                .iter()
                .map(|list| list.key)
                .collect()
        };
        assert_eq!(keys(&read), ["authored", "team"]);
        read.toggle_github_list(folder, "review").unwrap();
        assert_eq!(keys(&read), ["authored", "review", "team"]);
        read.toggle_github_list(folder, "authored").unwrap();
        read.toggle_github_list(folder, "review").unwrap();
        // The last one stays.
        read.toggle_github_list(folder, "team").unwrap();
        assert_eq!(keys(&read), ["team"]);
    }

    #[test]
    fn moves_a_folder_to_another_spaces_pinned_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let folder = sidebar.add_folder(home.today, "Docs").unwrap();
        let tab = sidebar.add_tab(folder, "https://d.test/", "D").unwrap();
        sidebar.select(home.id, tab).unwrap();
        sidebar.move_to_space(folder, work).unwrap();
        let work = sidebar.spaces()[1].clone();
        assert_eq!(children(&sidebar, work.pinned), [folder]);
        assert!(children(&sidebar, home.today).is_empty());
        assert_eq!(sidebar.displayed().selected, None);
        // Pinned, its tabs keep their url.
        assert!(sidebar.is_pinned(tab));
    }

    #[test]
    fn moves_tabs_and_folders_to_a_space_keeping_pinned_tabs_pinned() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let today = sidebar.add_tab(home.today, "https://t.test/", "T").unwrap();
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let pinned = sidebar.add_tab(folder, "https://p.test/", "P").unwrap();
        let left = sidebar.add_tab(home.today, "https://l.test/", "L").unwrap();
        let docs = sidebar.add_folder(home.today, "Docs").unwrap();
        let inside = sidebar.add_tab(docs, "https://i.test/", "I").unwrap();
        // In the sidebar's order, whatever the selection's, a tab moving with its folder.
        let moved = sidebar
            .move_all_to_space(&[today, inside, docs, pinned], work)
            .unwrap();
        assert_eq!(moved, [pinned, today, docs]);
        let work = sidebar.spaces()[1].clone();
        assert_eq!(children(&sidebar, work.pinned), [pinned, docs]);
        assert_eq!(children(&sidebar, work.today), [today]);
        assert_eq!(children(&sidebar, docs), [inside]);
        assert_eq!(children(&sidebar, home.today), [left]);
        assert!(children(&sidebar, folder).is_empty());
    }

    #[test]
    fn puts_tabs_in_a_folder_at_the_first_pinned_ones_place() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let first = sidebar
            .add_tab(home.pinned, "https://a.test/", "A")
            .unwrap();
        let second = sidebar
            .add_tab(home.pinned, "https://b.test/", "B")
            .unwrap();
        let other = sidebar
            .add_tab(home.pinned, "https://c.test/", "C")
            .unwrap();
        let split = sidebar.add_tab(home.today, "https://d.test/", "D").unwrap();
        let beside = sidebar.add_tab(home.today, "https://e.test/", "E").unwrap();
        let joined = sidebar.split(beside, split).unwrap();
        let folder = sidebar
            .folder_with(&[beside, other, second, split], "Untitled")
            .unwrap();
        assert_eq!(children(&sidebar, home.pinned), [first, folder]);
        // A split moves whole, once, and its tabs become pinned.
        assert_eq!(children(&sidebar, folder), [second, other, joined]);
        assert!(sidebar.is_pinned(split));
        assert!(children(&sidebar, home.today).is_empty());
    }

    #[test]
    fn puts_today_tabs_in_a_folder_at_the_end_of_the_pinned_ones() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let pinned = sidebar
            .add_tab(home.pinned, "https://a.test/", "A")
            .unwrap();
        let tab = sidebar.add_tab(home.today, "https://b.test/", "B").unwrap();
        let folder = sidebar.folder_with(&[tab], "Untitled").unwrap();
        assert_eq!(children(&sidebar, home.pinned), [pinned, folder]);
        assert_eq!(children(&sidebar, folder), [tab]);
        assert_eq!(sidebar.folder_with(&[], "Untitled"), Err(Error::NotATab));
    }

    #[test]
    fn turns_a_folder_into_a_space_of_the_same_profile() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Research").unwrap();
        let tab = sidebar.add_tab(folder, "https://r.test/", "R").unwrap();
        let nested = sidebar.add_folder(folder, "Papers").unwrap();
        sidebar.select(home.id, tab).unwrap();
        let space = sidebar.folder_to_space(folder).unwrap();
        let created = sidebar.displayed().clone();
        assert_eq!(created.id, space);
        assert_eq!(
            (created.title.as_str(), created.profile),
            ("Research", home.profile)
        );
        assert_eq!(children(&sidebar, created.pinned), [tab, nested]);
        assert_eq!(created.selected, Some(tab));
        assert_eq!(sidebar.spaces()[0].selected, None);
        assert!(sidebar.node(folder).is_none());
        assert_eq!(sidebar.folder_to_space(tab), Err(Error::NotAFolder));
    }

    #[test]
    fn turns_a_space_into_a_folder_of_another_and_back() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let profile = home.profile;
        let work = sidebar.add_space("Work", profile).unwrap();
        let space = sidebar.space(work).unwrap().clone();
        let kept = sidebar.add_folder(home.pinned, "Kept").unwrap();
        let pinned = sidebar
            .add_tab(space.pinned, "https://p.test/", "P")
            .unwrap();
        let nested = sidebar.add_folder(space.pinned, "Nested").unwrap();
        let today = sidebar.open_tab(work, "https://t.test/").unwrap();
        sidebar.select(work, today).unwrap();
        sidebar.display(work).unwrap();
        assert_eq!(
            sidebar.space_to_folder(work, work).unwrap_err(),
            Error::UnknownSpace
        );

        let deleted = sidebar.space_to_folder(work, home.id).unwrap();
        assert_eq!(sidebar.spaces().len(), 1);
        assert_eq!(sidebar.displayed().id, home.id);
        // First among the pinned tabs, named after the Space: its pinned rows, then its "Today"
        // tabs in a folder, pinned now.
        let [folder, after] = children(&sidebar, home.pinned)[..] else {
            panic!("two rows")
        };
        assert_eq!(after, kept);
        assert!(
            matches!(&sidebar.node(folder).unwrap().kind, NodeKind::Folder { title, .. } if title == "Work")
        );
        let [p, n, t] = children(&sidebar, folder)[..] else {
            panic!("three rows")
        };
        assert_eq!((p, n), (pinned, nested));
        assert!(
            matches!(&sidebar.node(t).unwrap().kind, NodeKind::Folder { title, .. } if title == "Today")
        );
        assert_eq!(children(&sidebar, t), [today]);
        assert!(sidebar.is_pinned(today));

        sidebar.select(home.id, today).unwrap();
        assert_eq!(sidebar.restore_space(deleted), Ok(work));
        assert_eq!(sidebar.displayed().id, work);
        assert_eq!(children(&sidebar, home.pinned), [kept]);
        assert_eq!(children(&sidebar, space.pinned), [pinned, nested]);
        assert_eq!(children(&sidebar, space.today), [today]);
        assert!(!sidebar.is_pinned(today));
        assert_eq!(sidebar.space(work).unwrap().selected, Some(today));
        assert_eq!(sidebar.space(home.id).unwrap().selected, None);
        assert!(sidebar.node(folder).is_none() && sidebar.node(t).is_none());
    }

    #[test]
    fn turns_a_space_without_today_tabs_into_a_plain_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let pinned = sidebar.space(work).unwrap().pinned;
        let tab = sidebar.add_tab(pinned, "https://p.test/", "P").unwrap();
        sidebar.space_to_folder(work, home.id).unwrap();
        let folder = children(&sidebar, home.pinned)[0];
        assert_eq!(children(&sidebar, folder), [tab]);
    }

    #[test]
    fn names_a_tab_until_its_name_is_blanked() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        sidebar.tab_mut(tab).unwrap().title = "Page".to_string();
        sidebar.rename(tab, "  Mine ").unwrap();
        assert_eq!(sidebar.tab_mut(tab).unwrap().label(), "Mine");
        sidebar.rename(tab, " ").unwrap();
        assert_eq!(sidebar.tab_mut(tab).unwrap().label(), "Page");
        let folder = sidebar.add_folder(home.pinned, "Folder").unwrap();
        sidebar.rename(folder, "Work").unwrap();
        assert_eq!(sidebar.rename(folder, " "), Err(Error::EmptyTitle));
        assert_eq!(sidebar.rename(home.today, "x"), Err(Error::NotATab));
    }

    #[test]
    fn changes_the_url_a_pinned_tab_goes_back_to() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let pinned = sidebar
            .add_tab(home.pinned, "https://a.test/", "A")
            .unwrap();
        sidebar.set_saved_url(pinned, " https://b.test/ ").unwrap();
        assert_eq!(
            sidebar.tab_mut(pinned).unwrap().saved_url.as_deref(),
            Some("https://b.test/")
        );
        assert_eq!(sidebar.set_saved_url(pinned, " "), Err(Error::EmptyTitle));
        let today = sidebar.open_tab(home.id, "https://t.test/").unwrap();
        assert_eq!(
            sidebar.set_saved_url(today, "https://b.test/"),
            Err(Error::NotPinned)
        );
    }

    #[test]
    fn mutes_and_unmutes_a_tab() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        assert_eq!(sidebar.toggle_mute(tab), Ok(true));
        assert_eq!(sidebar.toggle_mute(tab), Ok(false));
        assert_eq!(sidebar.toggle_mute(home.today), Err(Error::NotATab));
    }

    #[test]
    fn starts_with_a_profile_and_an_empty_space() {
        let sidebar = Sidebar::default();
        assert_eq!(sidebar.profiles().len(), 1);
        let home = home(&sidebar);
        assert_eq!(home.profile, sidebar.profiles()[0].id);
        assert!(children(&sidebar, home.pinned).is_empty());
        assert!(children(&sidebar, home.today).is_empty());
    }

    #[test]
    fn a_new_profile_has_no_favorites() {
        let mut sidebar = Sidebar::default();
        sidebar.add_profile("Work");
        for profile in sidebar.profiles() {
            assert!(children(&sidebar, profile.favorites).is_empty());
        }
        assert_ne!(
            sidebar.profiles()[0].favorites,
            sidebar.profiles()[1].favorites
        );
    }

    #[test]
    fn creates_a_profile_for_the_spaces_picked() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let office = sidebar
            .add_space("Office", sidebar.profiles()[0].id)
            .unwrap();
        let work = sidebar.create_profile(" Work ", &[office]).unwrap();
        let profile = &sidebar.profiles()[1];
        assert_eq!((profile.id, profile.name.as_str()), (work, "Work"));
        assert_eq!(profile.color, Color::Purple);
        assert_eq!(sidebar.spaces()[1].profile, work);
        assert_ne!(sidebar.spaces()[0].profile, work);
        // Like Arc's, a profile no Space uses yet.
        let unused = sidebar.create_profile("Later", &[]).unwrap();
        assert!(sidebar.spaces().iter().all(|s| s.profile != unused));
        assert_eq!(sidebar.create_profile(" ", &[]), Err(Error::EmptyTitle));
        assert_eq!(sidebar.create_profile("work", &[]), Err(Error::NameTaken));
        assert_eq!(
            sidebar.create_profile("Elsewhere", &[home, SpaceId(999)]),
            Err(Error::UnknownSpace)
        );
        assert_eq!(sidebar.spaces()[0].profile, sidebar.profiles()[0].id);
        assert_eq!(sidebar.profiles().len(), 3);
        assert_eq!(sidebar.spaces().len(), 2);
    }

    #[test]
    fn archives_a_tab_closed_by_the_user_first() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar
            .open_tab(home.id, "https://closed.example/")
            .unwrap();
        let closed = sidebar.tab_mut(tab).unwrap().clone();
        sidebar.remove(tab).unwrap();
        sidebar.archive_closed(closed, home.id, 7);
        let archived = &sidebar.archive()[0];
        assert_eq!(archived.tab.url, "https://closed.example/");
        assert_eq!(
            (archived.space, archived.archived_at, archived.manual),
            (home.id, 7, true)
        );
    }

    #[test]
    fn archives_the_today_tabs_left_unshown_too_long() {
        const HOUR: u64 = 60 * 60 * 1000;
        let mut sidebar = Sidebar::default();
        let space = sidebar.displayed().id;
        let profile = sidebar.profiles()[0].id;
        let old = sidebar.open_tab(space, "https://old.example/").unwrap();
        let shown = sidebar.open_tab(space, "https://shown.example/").unwrap();
        let recent = sidebar.open_tab(space, "https://recent.example/").unwrap();
        let unseen = sidebar.open_tab(space, "https://unseen.example/").unwrap();
        sidebar.touch(old, 0);
        sidebar.touch(shown, 0);
        sidebar.touch(recent, 11 * HOUR);
        sidebar.select(space, shown).unwrap();
        // The default keeps them 12 hours.
        assert_eq!(sidebar.archive_due(12 * HOUR), 1);
        assert_eq!(sidebar.archive()[0].tab.url, "https://old.example/");
        assert_eq!(sidebar.archive()[0].archived_at, 12 * HOUR);
        assert!(sidebar.node(old).is_none() && sidebar.node(shown).is_some());
        // The tab never shown counts from the first check.
        assert_eq!(sidebar.archive_due(23 * HOUR), 1);
        assert!(sidebar.node(recent).is_none() && sidebar.node(unseen).is_some());
        assert_eq!(sidebar.archive_due(24 * HOUR), 1);
        assert_eq!(sidebar.archive().len(), 3);
        sidebar
            .set_archive_after(profile, ArchiveAfter::Never)
            .unwrap();
        sidebar.touch(shown, 0);
        sidebar.select(space, old).ok();
        assert_eq!(sidebar.archive_due(1000 * HOUR), 0);
    }

    #[test]
    fn restores_an_archived_tab_to_its_space_or_the_displayed_one() {
        let mut sidebar = Sidebar::default();
        let space = sidebar.displayed().id;
        let tab = sidebar.open_tab(space, "https://old.example/").unwrap();
        sidebar.touch(tab, 0);
        sidebar.archive_due(u64::MAX / 2);
        let (to, restored) = sidebar.restore(0, 5).unwrap();
        assert_eq!(to, space);
        assert!(sidebar.archive().is_empty());
        let NodeKind::Tab(tab) = sidebar.node(restored).unwrap().kind.clone() else {
            panic!("a tab")
        };
        assert_eq!(
            (tab.url.as_str(), tab.last_shown),
            ("https://old.example/", Some(5))
        );
        assert_eq!(sidebar.restore(0, 5), Err(Error::UnknownNode));
        let gone = serde_json::from_str("999").unwrap();
        let archived = Archived {
            tab,
            space: gone,
            archived_at: 1,
            manual: false,
        };
        sidebar.add_archived(vec![archived]);
        assert_eq!(sidebar.restore(0, 6).unwrap().0, space);
    }

    #[test]
    fn pins_extensions_in_the_order_they_are_pinned() {
        let mut sidebar = Sidebar::default();
        let id = sidebar.profiles()[0].id;
        sidebar.pin_extension(id, "dark", true).unwrap();
        sidebar.pin_extension(id, "block", true).unwrap();
        sidebar.pin_extension(id, "dark", true).unwrap();
        assert_eq!(sidebar.profiles()[0].pinned_extensions, ["block", "dark"]);
        sidebar.pin_extension(id, "block", false).unwrap();
        assert_eq!(sidebar.profiles()[0].pinned_extensions, ["dark"]);
        let unknown = serde_json::from_str("999").unwrap();
        assert_eq!(
            sidebar.pin_extension(unknown, "dark", true),
            Err(Error::UnknownProfile)
        );
    }

    #[test]
    fn a_profile_suggests_searches_until_told_not_to() {
        let mut sidebar = Sidebar::default();
        let id = sidebar.profiles()[0].id;
        assert!(sidebar.profiles()[0].search_suggestions);
        sidebar.set_search_suggestions(id, false).unwrap();
        assert!(!sidebar.profiles()[0].search_suggestions);
        let mut saved = serde_json::to_value(&sidebar.profiles()[0]).unwrap();
        saved.as_object_mut().unwrap().remove("search_suggestions");
        let profile: Profile = serde_json::from_value(saved).unwrap();
        assert!(profile.search_suggestions);
    }

    #[test]
    fn a_profile_searches_with_google_until_another_engine_is_picked() {
        let mut sidebar = Sidebar::default();
        let id = sidebar.profiles()[0].id;
        assert_eq!(sidebar.profiles()[0].search_engine, SearchEngine::Google);
        sidebar.set_search_engine(id, SearchEngine::Ecosia).unwrap();
        assert_eq!(sidebar.profiles()[0].search_engine, SearchEngine::Ecosia);
        let unknown = serde_json::from_str("999").unwrap();
        assert_eq!(
            sidebar.set_search_engine(unknown, SearchEngine::Bing),
            Err(Error::UnknownProfile)
        );
    }

    #[test]
    fn deletes_a_profile_no_space_uses_but_the_default_one() {
        let mut sidebar = Sidebar::default();
        let default = sidebar.profiles()[0].id;
        let work = sidebar.create_profile("Work", &[]).unwrap();
        let office = sidebar.add_space("Office", work).unwrap();
        let tab = sidebar.open_tab(office, "https://work.example/").unwrap();
        let favorites = sidebar.profiles()[1].favorites;
        sidebar.move_node(tab, favorites, 0).unwrap();
        assert_eq!(sidebar.delete_profile(work), Err(Error::ProfileInUse));
        assert_eq!(sidebar.delete_profile(default), Err(Error::DefaultProfile));
        sidebar.set_space_profile(office, default).unwrap();
        sidebar.delete_profile(work).unwrap();
        assert_eq!(sidebar.profiles().len(), 1);
        assert!(sidebar.node(favorites).is_none());
        assert!(sidebar.node(tab).is_none());
        assert_eq!(sidebar.delete_profile(work), Err(Error::UnknownProfile));
    }

    #[test]
    fn keeps_where_each_profile_downloads() {
        let mut sidebar = Sidebar::default();
        let id = sidebar.profiles()[0].id;
        assert_eq!(
            sidebar.profiles()[0].download_location,
            DownloadLocation::Downloads
        );
        let folder = DownloadLocation::Folder("/tmp/Work".to_string());
        sidebar.set_download_location(id, folder.clone()).unwrap();
        assert_eq!(sidebar.profiles()[0].download_location, folder);
        assert_eq!(
            serde_json::to_string(&folder).unwrap(),
            r#"{"folder":"/tmp/Work"}"#
        );
        assert_eq!(
            serde_json::to_string(&DownloadLocation::Ask).unwrap(),
            r#""ask""#
        );
        assert_eq!(
            sidebar.set_download_location(ProfileId(999), DownloadLocation::Ask),
            Err(Error::UnknownProfile)
        );
    }

    #[test]
    fn renames_and_recolors_a_profile() {
        let mut sidebar = Sidebar::default();
        let id = sidebar.profiles()[0].id;
        sidebar.rename_profile(id, "Personal").unwrap();
        sidebar.set_profile_color(id, Color::Green).unwrap();
        assert_eq!(sidebar.rename_profile(id, " "), Err(Error::EmptyTitle));
        sidebar.create_profile("Work", &[]).unwrap();
        assert_eq!(sidebar.rename_profile(id, "work "), Err(Error::NameTaken));
        sidebar.rename_profile(id, " personal ").unwrap();
        sidebar.rename_profile(id, "Personal").unwrap();
        let profile = &sidebar.profiles()[0];
        assert_eq!(
            (profile.name.as_str(), profile.color),
            ("Personal", Color::Green)
        );
        let unknown = ProfileId(999);
        assert_eq!(
            sidebar.rename_profile(unknown, "a"),
            Err(Error::UnknownProfile)
        );
        assert_eq!(
            sidebar.set_profile_color(unknown, Color::Red),
            Err(Error::UnknownProfile)
        );
    }

    #[test]
    fn a_profile_saved_without_a_color_is_purple() {
        let json = r#"{ "id": 1, "name": "Default", "favorites": 2 }"#;
        let profile: Profile = serde_json::from_str(json).unwrap();
        assert_eq!(profile.color, Color::Purple);
    }

    #[test]
    fn moves_a_tab_into_the_favorites() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        sidebar.move_node(tab, favorites, 0).unwrap();
        assert!(children(&sidebar, home.today).is_empty());
        assert_eq!(children(&sidebar, favorites), [tab]);
        assert_eq!(sidebar.node(tab).unwrap().parent, Some(favorites));
    }

    #[test]
    fn refuses_a_favorite_beyond_the_limit_but_reorders_them() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        for _ in 0..MAX_FAVORITES {
            sidebar.add_tab(favorites, "https://a.test/", "a").unwrap();
        }
        let tab = sidebar.open_tab(home.id, "https://b.test/").unwrap();
        assert_eq!(
            sidebar.move_node(tab, favorites, 0),
            Err(Error::FavoritesFull)
        );
        assert_eq!(children(&sidebar, home.today), [tab]);
        assert_eq!(
            sidebar.add_tab(favorites, "https://c.test/", "c"),
            Err(Error::FavoritesFull)
        );
        let first = children(&sidebar, favorites)[0];
        sidebar.move_node(first, favorites, usize::MAX).unwrap();
        assert_eq!(children(&sidebar, favorites).last(), Some(&first));
        assert_eq!(children(&sidebar, favorites).len(), MAX_FAVORITES);
    }

    #[test]
    fn hides_the_favorites_hint_until_a_favorite_is_added() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        sidebar.hide_favorites_hint(home.id).unwrap();
        assert!(sidebar.profiles()[0].favorites_hint_hidden);
        let tab = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        sidebar.move_node(tab, favorites, 0).unwrap();
        assert!(!sidebar.profiles()[0].favorites_hint_hidden);
        sidebar.hide_favorites_hint(home.id).unwrap();
        sidebar.add_tab(favorites, "https://b.test/", "b").unwrap();
        assert!(!sidebar.profiles()[0].favorites_hint_hidden);
        assert_eq!(
            sidebar.hide_favorites_hint(SpaceId(999)),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn a_profile_saved_without_the_hint_flag_shows_the_hint() {
        let json = r#"{ "id": 1, "name": "Default", "favorites": 2 }"#;
        let profile: Profile = serde_json::from_str(json).unwrap();
        assert!(!profile.favorites_hint_hidden);
    }

    #[test]
    fn clears_the_today_tabs_of_a_space_and_returns_them() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let a = sidebar.open_tab(home.id, "https://a.test/").unwrap();
        let folder = sidebar.add_folder(home.today, "Folder").unwrap();
        let b = sidebar.add_tab(folder, "https://b.test/", "b").unwrap();
        sidebar.toggle_folder(folder).unwrap();
        let c = sidebar.open_tab(home.id, "https://c.test/").unwrap();
        let d = sidebar.open_tab(home.id, "https://d.test/").unwrap();
        sidebar.split(d, c).unwrap();
        let pinned = sidebar
            .add_tab(home.pinned, "https://p.test/", "p")
            .unwrap();
        sidebar.select(home.id, a).unwrap();
        let removed = sidebar.clear_today(home.id).unwrap();
        let urls: Vec<_> = removed.iter().map(|tab| tab.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://a.test/",
                "https://b.test/",
                "https://c.test/",
                "https://d.test/"
            ]
        );
        assert!(children(&sidebar, home.today).is_empty());
        assert!(
            [a, b, c, d, folder]
                .iter()
                .all(|&id| sidebar.node(id).is_none())
        );
        assert_eq!(children(&sidebar, home.pinned), [pinned]);
        assert_eq!(sidebar.displayed().selected, None);
        assert_eq!(sidebar.clear_today(home.id).unwrap(), []);
        assert_eq!(sidebar.clear_today(SpaceId(999)), Err(Error::UnknownSpace));
    }

    #[test]
    fn keeps_the_favorites_root() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        assert_eq!(sidebar.remove(favorites), Err(Error::RootNode));
        assert_eq!(
            sidebar.move_node(favorites, home.pinned, 0),
            Err(Error::RootNode)
        );
    }

    #[test]
    fn selects_a_favorite_in_any_space_of_its_profile() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        let a = sidebar.open_tab(home.id, "a").unwrap();
        let b = sidebar.open_tab(home.id, "b").unwrap();
        sidebar.move_node(a, favorites, usize::MAX).unwrap();
        sidebar.move_node(b, favorites, usize::MAX).unwrap();
        sidebar.select(home.id, a).unwrap();
        sidebar.select(work, a).unwrap();
        assert_eq!(sidebar.spaces()[1].selected, Some(a));
        sidebar.remove(a).unwrap();
        assert_eq!(sidebar.spaces()[0].selected, None);
        assert_eq!(sidebar.spaces()[1].selected, None);
    }

    #[test]
    fn closing_a_favorite_deselects_it_and_keeps_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let a = sidebar.open_tab(home.id, "a").unwrap();
        let b = sidebar.open_tab(home.id, "b").unwrap();
        let favorite = sidebar.open_tab(home.id, "favorite").unwrap();
        let other = sidebar.open_tab(home.id, "other").unwrap();
        sidebar.move_node(favorite, favorites, usize::MAX).unwrap();
        sidebar.move_node(other, favorites, usize::MAX).unwrap();
        assert!(sidebar.is_favorite(favorite));
        assert!(!sidebar.is_favorite(a));
        sidebar.select(home.id, favorite).unwrap();
        assert_eq!(sidebar.close_in_place(home.id, favorite), Ok(Some(b)));
        assert_eq!(sidebar.spaces()[0].selected, None);
        assert_eq!(children(&sidebar, favorites), [favorite, other]);
        sidebar.remove(a).unwrap();
        sidebar.remove(b).unwrap();
        assert_eq!(sidebar.close_in_place(home.id, favorite), Ok(None));
    }

    #[test]
    fn closing_a_favorite_returns_to_its_opener() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let opener = sidebar.open_tab(home.id, "opener").unwrap();
        sidebar.open_tab(home.id, "last").unwrap();
        sidebar.select(home.id, opener).unwrap();
        let favorite = sidebar.open_tab(home.id, "favorite").unwrap();
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert_eq!(sidebar.close_in_place(home.id, favorite), Ok(Some(opener)));
        assert_eq!(
            sidebar.close_in_place(SpaceId(999), favorite),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn pins_a_tab_with_its_url_and_unpins_it_to_the_top_of_today() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let first = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let a = sidebar.open_tab(home.id, "a").unwrap();
        let b = sidebar.open_tab(home.id, "b").unwrap();
        sidebar.toggle_pin(home.id, b).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [first, b]);
        assert!(sidebar.is_pinned(b));
        assert!(!sidebar.is_pinned(a));
        assert_eq!(sidebar.tab_mut(b).unwrap().saved_url.as_deref(), Some("b"));
        sidebar.toggle_pin(home.id, b).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [first]);
        assert_eq!(children(&sidebar, home.today), [b, a]);
        assert_eq!(sidebar.tab_mut(b).unwrap().saved_url, None);
        assert_eq!(sidebar.toggle_pin(home.id, first), Err(Error::NotATab));
    }

    #[test]
    fn unpins_a_tab_from_a_pinned_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        sidebar.move_node(tab, folder, 0).unwrap();
        assert!(sidebar.is_pinned(tab));
        sidebar.toggle_pin(home.id, tab).unwrap();
        assert!(children(&sidebar, folder).is_empty());
        assert_eq!(children(&sidebar, home.today), [tab]);
    }

    #[test]
    fn leaves_favorites_where_they_are_on_pin() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        sidebar.move_node(tab, favorites, 0).unwrap();
        sidebar.toggle_pin(home.id, tab).unwrap();
        assert_eq!(children(&sidebar, favorites), [tab]);
        assert!(!sidebar.is_pinned(tab));
    }

    fn saved_url(sidebar: &mut Sidebar, tab: NodeId) -> Option<String> {
        sidebar.tab_mut(tab).unwrap().saved_url.clone()
    }

    #[test]
    fn moving_a_tab_into_or_out_of_the_pinned_tabs_pins_or_unpins_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        sidebar.move_node(tab, folder, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab).as_deref(), Some("a"));
        sidebar.tab_mut(tab).unwrap().url = "b".to_string();
        sidebar.move_node(tab, home.pinned, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab).as_deref(), Some("a"));
        sidebar.move_node(tab, home.today, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab), None);
        sidebar.move_node(tab, home.pinned, 0).unwrap();
        sidebar.move_node(tab, favorites, 0).unwrap();
        assert!(sidebar.is_favorite(tab));
        assert_eq!(saved_url(&mut sidebar, tab), None);
    }

    #[test]
    fn moving_a_folder_pins_or_unpins_its_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let outer = sidebar.add_folder(home.today, "Outer").unwrap();
        let inner = sidebar.add_folder(outer, "Inner").unwrap();
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        sidebar.move_node(tab, inner, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab), None);
        sidebar.move_node(outer, home.pinned, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab).as_deref(), Some("a"));
        sidebar.move_node(outer, home.today, 0).unwrap();
        assert_eq!(saved_url(&mut sidebar, tab), None);
    }

    #[test]
    fn favorites_hold_only_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        assert_eq!(sidebar.move_node(folder, favorites, 0), Err(Error::NotATab));
        assert_eq!(children(&sidebar, home.pinned), [folder]);
    }

    #[test]
    fn closing_a_pinned_tab_keeps_it_and_its_title_and_takes_it_back_to_its_saved_url() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let today = sidebar.open_tab(home.id, "today").unwrap();
        let pinned = sidebar.open_tab(home.id, "saved").unwrap();
        sidebar.toggle_pin(home.id, pinned).unwrap();
        sidebar.select(home.id, pinned).unwrap();
        let tab = sidebar.tab_mut(pinned).unwrap();
        tab.url = "elsewhere".to_string();
        tab.title = "Elsewhere".to_string();
        assert_eq!(sidebar.close_in_place(home.id, pinned), Ok(Some(today)));
        assert_eq!(sidebar.spaces()[0].selected, None);
        assert_eq!(children(&sidebar, home.pinned), [pinned]);
        let tab = sidebar.tab_mut(pinned).unwrap();
        assert_eq!(
            (tab.url.as_str(), tab.title.as_str()),
            ("saved", "Elsewhere")
        );
    }

    #[test]
    fn closing_an_unselected_pinned_tab_keeps_the_selection() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let today = sidebar.open_tab(home.id, "today").unwrap();
        let pinned = sidebar.open_tab(home.id, "saved").unwrap();
        sidebar.toggle_pin(home.id, pinned).unwrap();
        sidebar.select(home.id, today).unwrap();
        sidebar.close_in_place(home.id, pinned).unwrap();
        assert_eq!(sidebar.spaces()[0].selected, Some(today));
    }

    #[test]
    fn spaces_can_share_a_profile() {
        let mut sidebar = Sidebar::default();
        let profile = sidebar.profiles()[0].id;
        let work = sidebar.add_space("Work", profile).unwrap();
        assert_eq!(sidebar.spaces()[1].id, work);
        assert_eq!(sidebar.spaces()[1].profile, profile);
    }

    #[test]
    fn creates_a_space_and_displays_it() {
        let mut sidebar = Sidebar::default();
        let work = sidebar.create_profile("Work", &[]).unwrap();
        let space = sidebar.create_space("Mail", work).unwrap();
        let created = sidebar.displayed();
        assert_eq!(created.id, space);
        assert_eq!((created.title.as_str(), created.profile), ("Mail", work));
        assert_eq!(
            (created.emoji.as_deref(), &created.theme),
            (None, &Theme::logo())
        );
        assert_eq!(sidebar.spaces().last().unwrap().id, space);
        assert_eq!(sidebar.create_space(" ", work), Err(Error::EmptyTitle));
        assert_eq!(
            sidebar.create_space("a", ProfileId(999)),
            Err(Error::UnknownProfile)
        );
        assert_eq!(sidebar.spaces().len(), 2);
        assert_eq!(sidebar.displayed().id, space);
    }

    #[test]
    fn saves_a_draft_space_only_once_named() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].clone();
        let draft = sidebar.create_draft_space("Space 2", home.profile).unwrap();
        let saved = sidebar.saved();
        assert_eq!(saved.spaces().len(), 1);
        assert_eq!(saved.displayed().id, home.id);
        assert_eq!(sidebar.spaces().len(), 2);
        sidebar.rename_space(draft, "Work").unwrap();
        assert_eq!(sidebar.saved().space(draft).unwrap().title, "Work");
    }

    #[test]
    fn drops_the_draft_space_displayed() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.displayed().clone();
        sidebar.create_draft_space("Space 2", home.profile).unwrap();
        sidebar.display(home.id).unwrap();
        sidebar.drop_draft();
        assert_eq!(sidebar.spaces().len(), 2);
        let draft = sidebar.spaces()[1].id;
        sidebar.display(draft).unwrap();
        sidebar.drop_draft();
        assert_eq!(sidebar.spaces().len(), 1);
        assert_eq!(sidebar.displayed().id, home.id);
        // A Space named stays.
        sidebar.create_space("Work", home.profile).unwrap();
        sidebar.drop_draft();
        assert_eq!(sidebar.displayed().title, "Work");
    }

    #[test]
    fn renames_a_space_and_sets_its_emoji_and_theme() {
        let mut sidebar = Sidebar::default();
        let id = home(&sidebar).id;
        sidebar.rename_space(id, "Personal").unwrap();
        sidebar.set_space_emoji(id, " 🏡 ").unwrap();
        let theme = Theme {
            colors: vec!["#6daee9".into(), "#f47a78".into(), "#dfe56b".into()],
            mode: Mode::Light,
            intensity: 0.8,
            noise: 0.0,
        };
        sidebar.set_space_theme(id, theme.clone()).unwrap();
        assert_eq!(sidebar.rename_space(id, " "), Err(Error::EmptyTitle));
        let space = home(&sidebar);
        assert_eq!(
            (space.title.as_str(), space.emoji.as_deref(), &space.theme),
            ("Personal", Some("🏡"), &theme)
        );
        // No color leaves the window's neutrals.
        let neutral = Theme {
            colors: Vec::new(),
            ..theme.clone()
        };
        sidebar.set_space_theme(id, neutral.clone()).unwrap();
        assert_eq!(home(&sidebar).theme, neutral);
        let four = Theme {
            colors: vec!["#000000".into(); 4],
            ..theme.clone()
        };
        let named = Theme {
            colors: vec!["blue".into()],
            ..theme.clone()
        };
        let strong = Theme {
            intensity: 1.5,
            ..theme.clone()
        };
        for invalid in [four, named, strong] {
            assert_eq!(
                sidebar.set_space_theme(id, invalid),
                Err(Error::InvalidTheme)
            );
        }
        assert_eq!(home(&sidebar).theme, neutral);
        sidebar.set_space_emoji(id, " ").unwrap();
        assert_eq!(home(&sidebar).emoji, None);
        let unknown = SpaceId(999);
        assert_eq!(sidebar.rename_space(unknown, "a"), Err(Error::UnknownSpace));
        assert_eq!(
            sidebar.set_space_emoji(unknown, "a"),
            Err(Error::UnknownSpace)
        );
        assert_eq!(
            sidebar.set_space_theme(unknown, Theme::default()),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn a_space_saved_without_an_emoji_or_a_color_has_none_and_is_purple() {
        let json = r#"{ "id": 3, "title": "Home", "profile": 1, "pinned": 4, "today": 5,
            "selected": null }"#;
        let space: Space = serde_json::from_str(json).unwrap();
        assert_eq!((space.emoji, space.theme), (None, Color::Purple.into()));
    }

    #[test]
    fn keeps_a_cached_icon_across_a_save() {
        let mut sidebar = Sidebar::default();
        let id = home(&sidebar).id;
        assert_eq!(home(&sidebar).cached_icon(), None);
        sidebar.set_space_emoji(id, "symbol:star.fill").unwrap();
        assert_eq!(home(&sidebar).cached_icon(), None);
        sidebar
            .set_space_emoji(id, "site:https://a.example/favicon.ico")
            .unwrap();
        let saved: Space =
            serde_json::from_value(serde_json::to_value(home(&sidebar)).unwrap()).unwrap();
        assert_eq!(saved.cached_icon(), Some("https://a.example/favicon.ico"));
        let image = "image:d41d8cd98f00b204e9800998ecf8427e";
        sidebar.set_space_emoji(id, image).unwrap();
        assert_eq!(home(&sidebar).cached_icon(), Some(image));
    }

    #[test]
    fn a_space_saved_with_a_color_takes_it_as_its_theme() {
        let json = r#"{ "id": 3, "title": "Home", "color": "green", "profile": 1, "pinned": 4,
            "today": 5, "selected": null }"#;
        let space: Space = serde_json::from_str(json).unwrap();
        assert_eq!(space.theme, Color::Green.into());
        let saved = serde_json::to_value(&space).unwrap();
        assert_eq!(saved["theme"]["colors"], serde_json::json!(["#30a46c"]));
        assert_eq!(saved.get("color"), None);
    }

    #[test]
    fn displays_the_first_space_until_another_is_displayed() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        assert_eq!(sidebar.displayed().id, home.id);
        sidebar.display(work).unwrap();
        assert_eq!(sidebar.displayed().id, work);
        assert_eq!(sidebar.display(SpaceId(999)), Err(Error::UnknownSpace));
        assert_eq!(sidebar.displayed().id, work);
    }

    #[test]
    fn a_view_shows_its_space_and_tabs_again_but_those_gone() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let first = sidebar.add_tab(home.today, "https://a.test/", "a").unwrap();
        let second = sidebar.add_tab(home.today, "https://b.test/", "b").unwrap();
        sidebar.select(home.id, first).unwrap();
        sidebar.display(work).unwrap();
        let view = sidebar.view();
        // A new window shows the same Space, without a tab.
        let new = sidebar.new_window_view();
        sidebar.display(home.id).unwrap();
        sidebar.select(home.id, second).unwrap();
        sidebar.set_view(&new);
        assert_eq!(sidebar.displayed().id, work);
        sidebar.set_view(&view);
        assert_eq!(sidebar.displayed().id, work);
        assert_eq!(sidebar.space(home.id).unwrap().selected, Some(first));
        // Each view keeps its folders collapsed or not.
        let folder = sidebar.add_folder(home.pinned, "Work").unwrap();
        sidebar.toggle_folder(folder).unwrap();
        let collapsed = sidebar.view();
        sidebar.set_view(&view);
        assert!(matches!(
            sidebar.node(folder).unwrap().kind,
            NodeKind::Folder { expanded: true, .. }
        ));
        sidebar.set_view(&collapsed);
        assert!(matches!(
            sidebar.node(folder).unwrap().kind,
            NodeKind::Folder {
                expanded: false,
                ..
            }
        ));
        // A tab closed meanwhile is no longer selected.
        sidebar.remove(first).unwrap();
        sidebar.select(home.id, second).unwrap();
        sidebar.set_view(&view);
        assert_eq!(sidebar.space(home.id).unwrap().selected, None);
    }

    #[test]
    fn url_routing_sends_links_of_unknown_or_deleted_spaces_to_the_space_shown_last() {
        use crate::url_routing::{Match, Route};
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let route = |text: &str, destination| Route {
            matching: Match::Contains,
            text: text.to_string(),
            destination,
        };
        sidebar.set_url_routing(UrlRouting {
            routes: vec![
                route("a", Destination::Space(work)),
                route("b", Destination::Space(SpaceId(999))),
            ],
            default: Destination::Space(work),
        });
        assert_eq!(
            sidebar.url_routing().routes[0].destination,
            Destination::Space(work)
        );
        assert_eq!(
            sidebar.url_routing().routes[1].destination,
            Destination::MostRecentSpace
        );
        sidebar.delete_space(work).unwrap();
        assert_eq!(
            sidebar.url_routing().routes[0].destination,
            Destination::MostRecentSpace
        );
        assert_eq!(sidebar.url_routing().default, Destination::MostRecentSpace);
    }

    #[test]
    fn finds_a_space_by_number() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar).id;
        let work = sidebar.add_space("Work", sidebar.profiles()[0].id).unwrap();
        assert_eq!(sidebar.space_at(1), Some(home));
        assert_eq!(sidebar.space_at(2), Some(work));
        assert_eq!(sidebar.space_at(3), None);
        assert_eq!(sidebar.space_at(0), None);
    }

    #[test]
    fn finds_the_next_and_previous_space_without_wrapping_around() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar).id;
        let work = sidebar.add_space("Work", sidebar.profiles()[0].id).unwrap();
        let read = sidebar.add_space("Read", sidebar.profiles()[0].id).unwrap();
        assert_eq!(sidebar.next_space(true), Some(work));
        assert_eq!(sidebar.next_space(false), None);
        sidebar.display(work).unwrap();
        assert_eq!(sidebar.next_space(true), Some(read));
        assert_eq!(sidebar.next_space(false), Some(home));
        sidebar.display(read).unwrap();
        assert_eq!(sidebar.next_space(true), None);
    }

    #[test]
    fn each_space_keeps_its_selected_tab() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar).id;
        let work = sidebar.add_space("Work", sidebar.profiles()[0].id).unwrap();
        let read = sidebar.open_tab(home, "read").unwrap();
        let mail = sidebar.open_tab(work, "mail").unwrap();
        sidebar.select(home, read).unwrap();
        sidebar.select(work, mail).unwrap();
        sidebar.display(work).unwrap();
        sidebar.display(home).unwrap();
        assert_eq!(sidebar.displayed().selected, Some(read));
        assert_eq!(sidebar.spaces()[1].selected, Some(mail));
    }

    #[test]
    fn a_node_belongs_to_the_space_of_its_pinned_or_today_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let pinned = sidebar.open_tab(home.id, "pinned").unwrap();
        sidebar.move_node(pinned, folder, 0).unwrap();
        let today = sidebar.open_tab(work, "today").unwrap();
        let favorite = sidebar.open_tab(work, "favorite").unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert_eq!(sidebar.space_of(pinned), Some(home.id));
        assert_eq!(sidebar.space_of(today), Some(work));
        assert_eq!(sidebar.space_of(favorite), None);
        assert_eq!(sidebar.space_of(NodeId(999)), None);
    }

    #[test]
    fn a_node_shows_in_the_profile_of_its_favorites_or_its_space() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_profile("Work");
        let office = sidebar.add_space("Office", work).unwrap();
        let favorite = sidebar.open_tab(office, "favorite").unwrap();
        sidebar.move_node(favorite, home.today, 0).unwrap();
        let favorites = sidebar.profiles()[1].favorites;
        let folder = sidebar
            .add_folder(sidebar.spaces()[1].pinned, "Docs")
            .unwrap();
        let pinned = sidebar.open_tab(home.id, "pinned").unwrap();
        sidebar.move_node(pinned, folder, 0).unwrap();
        assert_eq!(sidebar.profile_of(favorite), Some(home.profile));
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert_eq!(sidebar.profile_of(favorite), Some(work));
        assert_eq!(sidebar.profile_of(pinned), Some(work));
        assert_eq!(sidebar.profile_of(home.today), Some(home.profile));
        assert_eq!(sidebar.profile_of(NodeId(999)), None);
    }

    #[test]
    fn a_space_needs_a_known_profile() {
        let mut sidebar = Sidebar::default();
        assert_eq!(
            sidebar.add_space("Work", ProfileId(999)),
            Err(Error::UnknownProfile)
        );
    }

    #[test]
    fn opens_tabs_at_the_end_of_today() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let first = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        let second = sidebar.open_tab(home.id, "https://example.org/").unwrap();
        assert_eq!(children(&sidebar, home.today), [first, second]);
        let NodeKind::Tab(tab) = &sidebar.node(first).unwrap().kind else {
            panic!("not a tab")
        };
        assert_eq!(tab.url, "https://example.com/");
    }

    #[test]
    fn updates_a_tab() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        sidebar.tab_mut(tab).unwrap().title = "Example".to_string();
        let NodeKind::Tab(tab) = &sidebar.node(tab).unwrap().kind else {
            panic!("not a tab")
        };
        assert_eq!(tab.title, "Example");
        assert_eq!(sidebar.tab_mut(home.today), None);
    }

    #[test]
    fn selects_a_tab_until_it_is_removed() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        sidebar.select(home.id, tab).unwrap();
        assert_eq!(sidebar.spaces()[0].selected, Some(tab));
        assert_eq!(sidebar.select(home.id, home.today), Err(Error::NotATab));
        assert_eq!(
            sidebar.select(home.id, NodeId(999)),
            Err(Error::UnknownNode)
        );
        sidebar.remove(tab).unwrap();
        assert_eq!(sidebar.spaces()[0].selected, None);
    }

    #[test]
    fn shows_the_next_tab_after_closing_one() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let a = sidebar.open_tab(home.id, "a").unwrap();
        let b = sidebar.open_tab(home.id, "b").unwrap();
        let c = sidebar.open_tab(home.id, "c").unwrap();
        assert_eq!(sidebar.next_after_close(b), Some(c));
        assert_eq!(sidebar.next_after_close(c), Some(b));
        sidebar.remove(b).unwrap();
        sidebar.remove(c).unwrap();
        assert_eq!(sidebar.next_after_close(a), None);
    }

    #[test]
    fn opens_tabs_below_the_selected_one_in_order() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let opener = sidebar.open_tab(home.id, "opener").unwrap();
        let older = sidebar.open_tab(home.id, "older").unwrap();
        sidebar.select(home.id, opener).unwrap();
        let first = sidebar.open_tab_below(home.id, "first").unwrap();
        let second = sidebar.open_tab_below(home.id, "second").unwrap();
        assert_eq!(
            children(&sidebar, home.today),
            [opener, first, second, older]
        );
        // Tabs opened from another tab start again right under it.
        sidebar.select(home.id, first).unwrap();
        let nested = sidebar.open_tab_below(home.id, "nested").unwrap();
        assert_eq!(
            children(&sidebar, home.today),
            [opener, first, nested, second, older]
        );
    }

    #[test]
    fn opens_tabs_below_the_selected_one_in_its_folder_or_split() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.today, "Folder").unwrap();
        let opener = sidebar.open_tab(home.id, "opener").unwrap();
        sidebar.move_node(opener, folder, 0).unwrap();
        sidebar.select(home.id, opener).unwrap();
        let opened = sidebar.open_tab_below(home.id, "opened").unwrap();
        assert_eq!(children(&sidebar, folder), [opener, opened]);

        let other = sidebar.open_tab(home.id, "other").unwrap();
        let split = sidebar.split(other, opener).unwrap();
        let below = sidebar.open_tab_below(home.id, "below").unwrap();
        assert_eq!(children(&sidebar, folder), [split, opened, below]);
    }

    #[test]
    fn opens_tabs_from_a_pinned_tab_or_a_favorite_with_the_today_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let today = sidebar.open_tab(home.id, "today").unwrap();
        let pinned = sidebar.add_tab(home.pinned, "pinned", "pinned").unwrap();
        sidebar.select(home.id, pinned).unwrap();
        let from_pinned = sidebar.open_tab_below(home.id, "a").unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        let favorite = sidebar.add_tab(favorites, "favorite", "favorite").unwrap();
        sidebar.select(home.id, favorite).unwrap();
        let from_favorite = sidebar.open_tab_below(home.id, "b").unwrap();
        assert_eq!(
            children(&sidebar, home.today),
            [today, from_pinned, from_favorite]
        );
        assert_eq!(children(&sidebar, home.pinned), [pinned]);
    }

    #[test]
    fn returns_to_the_opener_while_it_is_open() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let first = sidebar.open_tab(home.id, "first").unwrap();
        let opener = sidebar.open_tab(home.id, "opener").unwrap();
        sidebar.select(home.id, opener).unwrap();
        let opened = sidebar.open_tab(home.id, "opened").unwrap();
        sidebar.move_node(opened, home.today, 0).unwrap();
        assert_eq!(sidebar.next_after_close(opened), Some(opener));
        sidebar.remove(opener).unwrap();
        assert_eq!(sidebar.next_after_close(opened), Some(first));
    }

    #[test]
    fn moves_a_tab_into_a_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        sidebar.move_node(tab, folder, 0).unwrap();
        assert!(children(&sidebar, home.today).is_empty());
        assert_eq!(children(&sidebar, folder), [tab]);
        assert_eq!(sidebar.node(tab).unwrap().parent, Some(folder));
    }

    #[test]
    fn moves_to_a_position_clamped_to_the_end() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let a = sidebar.open_tab(home.id, "a").unwrap();
        let b = sidebar.open_tab(home.id, "b").unwrap();
        let c = sidebar.open_tab(home.id, "c").unwrap();
        sidebar.move_node(c, home.today, 0).unwrap();
        assert_eq!(children(&sidebar, home.today), [c, a, b]);
        sidebar.move_node(c, home.today, 99).unwrap();
        assert_eq!(children(&sidebar, home.today), [a, b, c]);
    }

    #[test]
    fn refuses_impossible_moves() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let outer = sidebar.add_folder(home.pinned, "Outer").unwrap();
        let inner = sidebar.add_folder(outer, "Inner").unwrap();
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        assert_eq!(
            sidebar.move_node(outer, inner, 0),
            Err(Error::MoveIntoItself)
        );
        assert_eq!(
            sidebar.move_node(outer, outer, 0),
            Err(Error::MoveIntoItself)
        );
        assert_eq!(sidebar.move_node(outer, tab, 0), Err(Error::NotAContainer));
        assert_eq!(
            sidebar.move_node(home.today, outer, 0),
            Err(Error::RootNode)
        );
    }

    fn folder_title(sidebar: &Sidebar, id: NodeId) -> String {
        match &sidebar.node(id).unwrap().kind {
            NodeKind::Folder { title, .. } => title.clone(),
            _ => panic!("not a folder"),
        }
    }

    fn folder_expanded(sidebar: &Sidebar, id: NodeId) -> bool {
        matches!(
            sidebar.node(id).unwrap().kind,
            NodeKind::Folder { expanded: true, .. }
        )
    }

    #[test]
    fn adds_a_tab_that_saves_its_url_when_pinned() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let pinned = sidebar.add_tab(folder, "a", "A").unwrap();
        let today = sidebar.add_tab(home.today, "b", "B").unwrap();
        assert_eq!(children(&sidebar, folder), [pinned]);
        assert_eq!(children(&sidebar, home.today), [today]);
        let tab = sidebar.tab_mut(pinned).unwrap().clone();
        assert_eq!(
            (
                tab.url.as_str(),
                tab.title.as_str(),
                tab.saved_url.as_deref()
            ),
            ("a", "A", Some("a"))
        );
        assert_eq!(saved_url(&mut sidebar, today), None);
        assert_eq!(sidebar.add_tab(today, "c", "C"), Err(Error::NotAContainer));
        assert_eq!(
            sidebar.add_tab(NodeId(999), "c", "C"),
            Err(Error::UnknownNode)
        );
    }

    #[test]
    fn adds_no_folder_to_the_favorites() {
        let mut sidebar = Sidebar::default();
        let favorites = sidebar.profiles()[0].favorites;
        assert_eq!(sidebar.add_folder(favorites, "Docs"), Err(Error::NotATab));
        assert!(children(&sidebar, favorites).is_empty());
    }

    #[test]
    fn renames_a_folder_to_a_title_that_is_not_blank() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "New Folder").unwrap();
        sidebar.rename_folder(folder, "Reading").unwrap();
        assert_eq!(sidebar.rename_folder(folder, " "), Err(Error::EmptyTitle));
        assert_eq!(folder_title(&sidebar, folder), "Reading");
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        assert_eq!(sidebar.rename_folder(tab, "b"), Err(Error::NotAFolder));
        assert_eq!(
            sidebar.rename_folder(home.pinned, "b"),
            Err(Error::NotAFolder)
        );
        assert_eq!(
            sidebar.rename_folder(NodeId(999), "b"),
            Err(Error::UnknownNode)
        );
    }

    #[test]
    fn collapses_and_expands_a_folder() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        assert!(folder_expanded(&sidebar, folder));
        sidebar.toggle_folder(folder).unwrap();
        assert!(!folder_expanded(&sidebar, folder));
        sidebar.toggle_folder(folder).unwrap();
        assert!(folder_expanded(&sidebar, folder));
        let tab = sidebar.open_tab(home.id, "a").unwrap();
        assert_eq!(sidebar.toggle_folder(tab), Err(Error::NotAFolder));
    }

    #[test]
    fn removes_a_folder_with_its_content() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let folder = sidebar.add_folder(home.pinned, "Docs").unwrap();
        let tab = sidebar.open_tab(home.id, "https://example.com/").unwrap();
        sidebar.move_node(tab, folder, 0).unwrap();
        sidebar.remove(folder).unwrap();
        assert!(children(&sidebar, home.pinned).is_empty());
        assert_eq!(sidebar.node(folder), None);
        assert_eq!(sidebar.node(tab), None);
        assert_eq!(sidebar.remove(home.pinned), Err(Error::RootNode));
    }

    #[test]
    fn moves_between_the_tabs_the_sidebar_shows_and_wraps_around() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let open = folder_with_tab(&mut sidebar, &home, "open");
        let shut = folder_with_tab(&mut sidebar, &home, "shut");
        sidebar.toggle_folder(shut.0).unwrap();
        let pinned = sidebar.open_tab(home.id, "pinned").unwrap();
        sidebar.move_node(pinned, home.pinned, usize::MAX).unwrap();
        let today = sidebar.open_tab(home.id, "today").unwrap();
        let favorite = sidebar.open_tab(home.id, "favorite").unwrap();
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert_eq!(sidebar.next_tab(home.id, true), Some(open.1));
        assert_eq!(sidebar.next_tab(home.id, false), Some(today));
        sidebar.select(home.id, open.1).unwrap();
        assert_eq!(sidebar.next_tab(home.id, true), Some(pinned));
        assert_eq!(sidebar.next_tab(home.id, false), Some(today));
        sidebar.select(home.id, today).unwrap();
        assert_eq!(sidebar.next_tab(home.id, true), Some(open.1));
        assert_eq!(sidebar.next_tab(home.id, false), Some(pinned));
        sidebar.select(home.id, favorite).unwrap();
        assert_eq!(sidebar.next_tab(home.id, true), Some(open.1));
    }

    #[test]
    fn moves_nowhere_without_tabs() {
        let sidebar = Sidebar::default();
        assert_eq!(sidebar.next_tab(home(&sidebar).id, true), None);
        assert_eq!(sidebar.next_tab(SpaceId(999), true), None);
    }

    /// A pinned folder holding one tab: (folder, tab).
    fn folder_with_tab(sidebar: &mut Sidebar, space: &Space, title: &str) -> (NodeId, NodeId) {
        let folder = sidebar.add_folder(space.pinned, title).unwrap();
        let tab = sidebar.open_tab(space.id, title).unwrap();
        sidebar.move_node(tab, folder, 0).unwrap();
        (folder, tab)
    }

    #[test]
    fn numbers_the_favorites_then_the_pinned_then_the_today_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let item = |sidebar: &Sidebar, number| sidebar.sidebar_item(home.id, number, true, false);
        assert_eq!(item(&sidebar, 1), None);
        assert_eq!(item(&sidebar, 9), None);
        let favorite = sidebar.open_tab(home.id, "favorite").unwrap();
        sidebar.move_node(favorite, favorites, 0).unwrap();
        let open = folder_with_tab(&mut sidebar, &home, "open");
        let shut = folder_with_tab(&mut sidebar, &home, "shut");
        sidebar.toggle_folder(shut.0).unwrap();
        let pinned = sidebar.open_tab(home.id, "pinned").unwrap();
        sidebar.move_node(pinned, home.pinned, usize::MAX).unwrap();
        let today = sidebar.open_tab(home.id, "today").unwrap();
        sidebar.move_node(today, home.today, usize::MAX).unwrap();
        // The folders themselves and the tabs of a collapsed one are not counted.
        assert_eq!(item(&sidebar, 1), Some(favorite));
        assert_eq!(item(&sidebar, 2), Some(open.1));
        assert_eq!(item(&sidebar, 3), Some(pinned));
        assert_eq!(item(&sidebar, 4), Some(today));
        assert_eq!(item(&sidebar, 5), None);
        assert_eq!(item(&sidebar, 0), None);
        // Without the favorites, the pinned tabs come first.
        assert_eq!(sidebar.sidebar_item(home.id, 1, false, false), Some(open.1));
        assert_eq!(sidebar.sidebar_item(home.id, 3, false, false), Some(today));
        assert_eq!(sidebar.sidebar_item(SpaceId(999), 1, true, false), None);
    }

    #[test]
    fn goes_to_the_last_item_with_9_or_to_the_ninth() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let tabs: Vec<_> = (0..10)
            .map(|i| sidebar.open_tab(home.id, &i.to_string()).unwrap())
            .collect();
        for &tab in &tabs {
            sidebar.move_node(tab, home.today, usize::MAX).unwrap();
        }
        assert_eq!(sidebar.sidebar_item(home.id, 9, true, false), Some(tabs[9]));
        assert_eq!(sidebar.sidebar_item(home.id, 9, true, true), Some(tabs[8]));
        sidebar.remove(tabs[9]).unwrap();
        sidebar.remove(tabs[8]).unwrap();
        assert_eq!(sidebar.sidebar_item(home.id, 9, true, false), Some(tabs[7]));
        assert_eq!(sidebar.sidebar_item(home.id, 9, true, true), None);
    }

    #[test]
    fn counts_a_split_once_by_its_first_tab() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let left = sidebar.open_tab(home.id, "left").unwrap();
        let right = sidebar.open_tab(home.id, "right").unwrap();
        let split = sidebar.split(right, left).unwrap();
        sidebar.move_node(split, favorites, usize::MAX).unwrap();
        let today = sidebar.open_tab(home.id, "today").unwrap();
        let first = sidebar.nodes[&split].children[0];
        assert_eq!(sidebar.sidebar_item(home.id, 1, true, false), Some(first));
        assert_eq!(sidebar.sidebar_item(home.id, 2, true, false), Some(today));
        assert_eq!(sidebar.sidebar_item(home.id, 9, true, false), Some(today));
    }

    #[test]
    fn numbers_the_favorites_of_each_profile() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.create_profile("Work", &[]).unwrap();
        let office = sidebar.add_space("Work", work).unwrap();
        let personal = sidebar.open_tab(home.id, "personal").unwrap();
        let job = sidebar.open_tab(office, "job").unwrap();
        let favorites = sidebar.favorites_of(home.id).unwrap();
        let work_favorites = sidebar.favorites_of(office).unwrap();
        assert_eq!(favorites, sidebar.profiles()[0].favorites);
        assert_eq!(work_favorites, sidebar.profiles()[1].favorites);
        sidebar.move_node(personal, favorites, 0).unwrap();
        sidebar.move_node(job, work_favorites, 0).unwrap();
        assert_eq!(
            sidebar.sidebar_item(home.id, 1, true, false),
            Some(personal)
        );
        assert_eq!(sidebar.sidebar_item(office, 1, true, false), Some(job));
        assert_eq!(sidebar.profile_of(job), Some(work));
        assert_eq!(sidebar.favorites_of(SpaceId(999)), None);
    }
    #[test]
    fn moves_a_tab_to_the_end_of_another_spaces_today_tabs() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let other = sidebar.open_tab(work, "other").unwrap();
        let tab = sidebar.open_tab(home.id, "tab").unwrap();
        sidebar.toggle_pin(home.id, tab).unwrap();
        sidebar.select(home.id, tab).unwrap();
        sidebar.move_to_space(tab, work).unwrap();
        let work = sidebar.spaces()[1].clone();
        assert_eq!(children(&sidebar, work.today), [other, tab]);
        assert!(children(&sidebar, home.pinned).is_empty());
        assert!(!sidebar.is_pinned(tab));
        assert_eq!(saved_url(&mut sidebar, tab), None);
        assert_eq!(sidebar.spaces()[0].selected, None);
        assert_eq!(sidebar.space_of(tab), Some(work.id));
    }

    #[test]
    fn leaves_a_tab_in_its_own_space_and_favorites_where_they_are() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        let pinned = sidebar.add_tab(home.pinned, "pinned", "pinned").unwrap();
        let favorite = sidebar.add_tab(favorites, "favorite", "favorite").unwrap();
        sidebar.move_to_space(pinned, home.id).unwrap();
        sidebar.move_to_space(favorite, work).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [pinned]);
        assert_eq!(children(&sidebar, favorites), [favorite]);
        assert_eq!(
            sidebar.move_to_space(home.pinned, work),
            Err(Error::NotATab)
        );
        assert_eq!(
            sidebar.move_to_space(NodeId(999), work),
            Err(Error::UnknownNode)
        );
        assert_eq!(
            sidebar.move_to_space(pinned, SpaceId(999)),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn lists_the_tabs_of_a_folder_and_of_the_folders_inside_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let (folder, first) = folder_with_tab(&mut sidebar, &home, "a");
        let inner = sidebar.add_folder(folder, "Inner").unwrap();
        let nested = sidebar.add_tab(inner, "b", "b").unwrap();
        let last = sidebar.add_tab(folder, "c", "c").unwrap();
        sidebar.toggle_folder(inner).unwrap();
        assert_eq!(sidebar.folder_tabs(folder), Ok(vec![first, nested, last]));
        assert_eq!(sidebar.folder_tabs(inner), Ok(vec![nested]));
        assert_eq!(sidebar.folder_tabs(first), Err(Error::NotAFolder));
        assert_eq!(sidebar.folder_tabs(NodeId(999)), Err(Error::UnknownNode));
    }
    #[test]
    fn collapses_a_space_and_expands_it_again() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar).id;
        assert!(!sidebar.spaces()[0].collapsed);
        sidebar.toggle_space(home).unwrap();
        assert!(sidebar.spaces()[0].collapsed);
        sidebar.toggle_space(home).unwrap();
        assert!(!sidebar.spaces()[0].collapsed);
        assert_eq!(sidebar.toggle_space(SpaceId(999)), Err(Error::UnknownSpace));
    }

    #[test]
    fn a_space_saved_without_the_flag_is_expanded() {
        let json = r#"{ "id": 1, "title": "Home", "profile": 2, "pinned": 3, "today": 4,
            "selected": null }"#;
        let space: Space = serde_json::from_str(json).unwrap();
        assert!(!space.collapsed);
    }

    #[test]
    fn attaches_a_space_to_another_profile_and_its_favorites() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar).id;
        let work = sidebar.add_profile("Work");
        sidebar.set_space_profile(home, work).unwrap();
        assert_eq!(sidebar.spaces()[0].profile, work);
        assert_eq!(
            sidebar.favorites_of(home),
            Some(sidebar.profiles()[1].favorites)
        );
        assert_eq!(
            sidebar.set_space_profile(home, ProfileId(999)),
            Err(Error::UnknownProfile)
        );
        assert_eq!(
            sidebar.set_space_profile(SpaceId(999), work),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn moves_a_space_in_sidebar_order_keeping_the_displayed_one() {
        let mut sidebar = Sidebar::default();
        let profile = sidebar.profiles()[0].id;
        let home = sidebar.spaces()[0].id;
        let work = sidebar.add_space("Work", profile).unwrap();
        let play = sidebar.add_space("Play", profile).unwrap();
        let order = |sidebar: &Sidebar| sidebar.spaces().iter().map(|s| s.id).collect::<Vec<_>>();
        sidebar.move_space(home, 2).unwrap();
        assert_eq!(order(&sidebar), [work, play, home]);
        sidebar.move_space(play, 0).unwrap();
        assert_eq!(order(&sidebar), [play, work, home]);
        sidebar.move_space(play, usize::MAX).unwrap();
        assert_eq!(order(&sidebar), [work, home, play]);
        assert_eq!(sidebar.displayed().id, home);
        assert_eq!(
            sidebar.move_space(SpaceId(999), 0),
            Err(Error::UnknownSpace)
        );
    }

    #[test]
    fn deletes_a_space_with_its_tabs_and_displays_its_neighbor() {
        let mut sidebar = Sidebar::default();
        let profile = sidebar.profiles()[0].id;
        let home = home(&sidebar).id;
        let work = sidebar.add_space("Work", profile).unwrap();
        let books = sidebar.add_space("Books", profile).unwrap();
        let tab = sidebar.open_tab(work, "a").unwrap();
        let work_space = sidebar.spaces()[1].clone();
        let (folder, pinned) = folder_with_tab(&mut sidebar, &work_space, "f");
        let nodes = sidebar.nodes.len();
        sidebar.display(work).unwrap();
        // Another Space selecting one of its tabs forgets it.
        sidebar.select(home, tab).unwrap();
        sidebar.delete_space(work).unwrap();
        assert_eq!(sidebar.displayed().id, books);
        assert_eq!(sidebar.space(home).unwrap().selected, None);
        assert_eq!(sidebar.spaces().len(), 2);
        assert_eq!(sidebar.nodes.len(), nodes - 5);
        for id in [tab, folder, pinned] {
            assert!(sidebar.node(id).is_none());
        }
        sidebar.delete_space(books).unwrap();
        assert_eq!(sidebar.displayed().id, home);
        assert_eq!(sidebar.delete_space(home).unwrap_err(), Error::LastSpace);
        assert_eq!(sidebar.delete_space(work).unwrap_err(), Error::UnknownSpace);
    }

    #[test]
    fn restores_a_deleted_space_where_it_was_with_its_tabs_and_links() {
        let mut sidebar = Sidebar::default();
        let profile = sidebar.profiles()[0].id;
        let work = sidebar.add_space("Work", profile).unwrap();
        sidebar.add_space("Books", profile).unwrap();
        let tab = sidebar.open_tab(work, "a").unwrap();
        sidebar.url_routing.default = Destination::Space(work);
        let before = sidebar.clone();
        let deleted = sidebar.delete_space(work).unwrap();
        assert_eq!(sidebar.restore_space(deleted), Ok(work));
        assert_eq!(sidebar.displayed().id, work);
        assert_eq!(sidebar.spaces()[1].id, work);
        assert_eq!(sidebar.space_of(tab), Some(work));
        assert_eq!(sidebar.url_routing, before.url_routing);
        sidebar.check_invariants().unwrap();
    }

    #[test]
    fn deleting_another_space_keeps_the_displayed_one() {
        let mut sidebar = Sidebar::default();
        let profile = sidebar.profiles()[0].id;
        let work = sidebar.add_space("Work", profile).unwrap();
        sidebar.display(work).unwrap();
        sidebar.delete_space(home(&sidebar).id).unwrap();
        assert_eq!(sidebar.displayed().id, work);
    }

    #[test]
    fn splits_easels_like_pages() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let first = sidebar.open_tab(home, &crate::easel::url(1)).unwrap();
        let second = sidebar.open_tab(home, &crate::easel::url(2)).unwrap();
        assert!(sidebar.split(first, second).is_ok());
    }

    #[test]
    fn splits_a_tab_with_another_in_its_place() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(c, a).unwrap();
        assert_eq!(children(&sidebar, home.today), [split, b]);
        assert_eq!(children(&sidebar, split), [a, c]);
        assert_eq!(sidebar.node(c).unwrap().parent, Some(split));
        assert_eq!((sidebar.row_of(a), sidebar.row_of(b)), (split, b));
        assert_eq!(sidebar.next_tab(home.id, true), Some(a));
        assert_eq!(sidebar.split(a, c), Err(Error::NotSplittable));
        assert_eq!(sidebar.split(b, b), Err(Error::NotSplittable));
        assert_eq!(sidebar.split(split, b), Err(Error::NotATab));
    }

    #[test]
    fn a_split_takes_up_to_four_tabs_each_with_an_equal_part() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c, d, e] =
            ["a", "b", "c", "d", "e"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(b, a).unwrap();
        assert_eq!(sidebar.split_layout(split).factors, [0.5, 0.5]);
        sidebar.set_split_factors(split, &[3.0, 1.0]).unwrap();
        assert_eq!(sidebar.split(c, a), Ok(split));
        assert_eq!(children(&sidebar, split), [a, c, b]);
        let factors = sidebar.split_layout(split).factors;
        assert!((factors[1] - 1.0 / 3.0).abs() < 1e-9);
        assert!((factors[0] / factors[2] - 3.0).abs() < 1e-9);
        sidebar.split(d, b).unwrap();
        assert_eq!(sidebar.split(e, d), Err(Error::SplitFull));
        assert_eq!(children(&sidebar, split), [a, c, b, d]);
        assert_eq!(sidebar.split_layout(split).factors[3], 0.25);
        sidebar.separate(a).unwrap();
        let factors = sidebar.split_layout(split).factors;
        assert!((factors.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert_eq!(factors.len(), 3);
    }

    #[test]
    fn a_tab_joins_a_split_before_its_target_or_after() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split_beside(b, a, true).unwrap();
        assert_eq!(children(&sidebar, split), [b, a]);
        sidebar.split_beside(c, a, true).unwrap();
        assert_eq!(children(&sidebar, split), [b, c, a]);
    }

    #[test]
    fn separates_or_removes_a_whole_split() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(b, a).unwrap();
        sidebar.split(c, b).unwrap();
        sidebar.separate_all(split).unwrap();
        assert_eq!(children(&sidebar, home.today), [a, b, c, d]);
        assert!(sidebar.node(split).is_none());
        let split = sidebar.split(b, a).unwrap();
        let removed = sidebar.remove_split(split).unwrap();
        assert_eq!(removed.len(), 2);
        assert_eq!(children(&sidebar, home.today), [c, d]);
        assert_eq!(sidebar.remove_split(c), Err(Error::UnknownNode));
    }

    #[test]
    fn keeps_a_split_stacked_and_its_parts_across_sessions() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b] = ["a", "b"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(b, a).unwrap();
        sidebar.set_split_stacked(split, true).unwrap();
        sidebar.set_split_factors(split, &[1.0, 3.0]).unwrap();
        assert_eq!(
            sidebar.set_split_factors(split, &[1.0]),
            Err(Error::NotSplittable)
        );
        assert_eq!(sidebar.set_split_stacked(a, true), Err(Error::UnknownNode));
        let saved: Sidebar =
            serde_json::from_str(&serde_json::to_string(&sidebar).unwrap()).unwrap();
        assert_eq!(
            saved.split_layout(split),
            SplitLayout {
                stacked: true,
                factors: vec![0.25, 0.75]
            }
        );
        sidebar.separate(b).unwrap();
        assert!(sidebar.splits.is_empty());
    }

    #[test]
    fn makes_a_split_a_favorite_but_splits_no_favorite_nor_moves_into_a_split() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        sidebar.move_node(a, favorites, 0).unwrap();
        assert_eq!(sidebar.split(b, a), Err(Error::NotSplittable));
        let split = sidebar.split(a, b).unwrap();
        assert!(children(&sidebar, favorites).is_empty());
        assert_eq!(sidebar.move_node(c, split, 0), Err(Error::NotAContainer));
        assert_eq!(sidebar.add_tab(split, "d", "d"), Err(Error::NotAContainer));
        sidebar.move_node(split, favorites, 0).unwrap();
        assert_eq!(children(&sidebar, favorites), [split]);
        assert!(sidebar.is_favorite(a) && sidebar.is_favorite(b));
        let folder = sidebar.add_folder(home.pinned, "f").unwrap();
        assert_eq!(sidebar.move_node(folder, favorites, 0), Err(Error::NotATab));
    }

    #[test]
    fn adds_a_split_of_two_to_four_new_tabs_even_among_favorites() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let pages = [("a", "A"), ("b", "B"), ("c", "C"), ("d", "D"), ("e", "E")];
        let split = sidebar.add_split(home.pinned, &pages[..2]).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [split]);
        let tabs = children(&sidebar, split);
        let tab = sidebar.tab_mut(tabs[1]).unwrap();
        assert_eq!(
            (tab.title.as_str(), tab.saved_url.as_deref()),
            ("B", Some("b"))
        );
        sidebar.add_split(favorites, &pages[..4]).unwrap();
        assert!(sidebar.is_favorite(children(&sidebar, favorites)[0]));
        assert_eq!(
            sidebar.add_split(home.today, &pages[..1]),
            Err(Error::NotSplittable)
        );
        assert_eq!(sidebar.add_split(home.today, &pages), Err(Error::SplitFull));
        assert_eq!(
            sidebar.add_split(split, &pages[..2]),
            Err(Error::NotAContainer)
        );
        assert!(children(&sidebar, home.today).is_empty());
        sidebar.check_invariants().unwrap();
    }

    #[test]
    fn a_split_left_with_one_tab_becomes_that_tab() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let first = sidebar.split(b, a).unwrap();
        assert_eq!(sidebar.next_after_close(a), Some(b));
        sidebar.remove(a).unwrap();
        assert_eq!(children(&sidebar, home.today), [b, c, d]);
        assert_eq!(sidebar.node(b).unwrap().parent, Some(home.today));
        assert!(sidebar.node(first).is_none());
        let second = sidebar.split(d, c).unwrap();
        sidebar.split(c, b).unwrap();
        assert_eq!(children(&sidebar, home.today)[1], d);
        assert!(sidebar.node(second).is_none());
    }

    #[test]
    fn moves_pins_and_closes_a_split_as_one_row() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let work = sidebar.add_space("Work", home.profile).unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(b, a).unwrap();
        sidebar.toggle_pin(home.id, b).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [split]);
        assert_eq!(saved_url(&mut sidebar, a).as_deref(), Some("a"));
        assert_eq!(sidebar.close_in_place(home.id, a), Ok(Some(c)));
        assert_eq!(children(&sidebar, home.pinned), [b, a]);
        let split = sidebar.split(a, b).unwrap();
        sidebar.select(home.id, a).unwrap();
        sidebar.move_to_space(b, work).unwrap();
        assert_eq!(children(&sidebar, sidebar.spaces()[1].today), [split]);
        assert_eq!(saved_url(&mut sidebar, a), None);
        assert_eq!(sidebar.spaces()[0].selected, None);
    }

    #[test]
    fn duplicates_a_tab_at_an_index_and_keeps_the_original() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b] = ["a", "b"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        sidebar.tab_mut(a).unwrap().title = "A".into();
        sidebar.tab_mut(a).unwrap().favicon = Some("a.ico".into());
        let copy = sidebar.duplicate(a, home.today, 1).unwrap();
        assert_eq!(children(&sidebar, home.today), [a, copy, b]);
        let tab = sidebar.tab_mut(copy).unwrap();
        assert_eq!((tab.url.as_str(), tab.title.as_str()), ("a", "A"));
        assert_eq!(tab.favicon.as_deref(), Some("a.ico"));
        let pinned = sidebar.duplicate(b, home.pinned, usize::MAX).unwrap();
        assert_eq!(children(&sidebar, home.pinned), [pinned]);
        assert_eq!(saved_url(&mut sidebar, pinned).as_deref(), Some("b"));
        assert_eq!(saved_url(&mut sidebar, b), None);
        let split = sidebar.split(b, a).unwrap();
        assert_eq!(sidebar.duplicate(split, home.today, 0), Err(Error::NotATab));
        assert_eq!(sidebar.duplicate(a, split, 0), Err(Error::NotAContainer));
    }

    #[test]
    fn splits_a_copy_of_a_tab_with_another_and_keeps_the_original() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let favorites = sidebar.profiles()[0].favorites;
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split_duplicate(c, a, false).unwrap();
        let copy = children(&sidebar, split)[1];
        assert_eq!(children(&sidebar, home.today), [split, b, c]);
        assert_eq!(children(&sidebar, split), [a, copy]);
        assert_eq!(sidebar.tab_mut(copy).unwrap().url, "c");
        sidebar.move_node(b, favorites, 0).unwrap();
        let count = sidebar.tabs().count();
        assert_eq!(
            sidebar.split_duplicate(c, b, false),
            Err(Error::NotSplittable)
        );
        assert_eq!(
            sidebar.split_duplicate(c, a, false),
            Err(Error::NotAContainer)
        );
        assert_eq!(sidebar.tabs().count(), count);
    }

    #[test]
    fn separates_a_tab_from_its_split_as_the_row_after_it() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(c, a).unwrap();
        sidebar.separate(a).unwrap();
        assert_eq!(children(&sidebar, home.today), [c, a, b]);
        assert!(sidebar.node(split).is_none());
        sidebar.separate(b).unwrap();
        assert_eq!(children(&sidebar, home.today), [c, a, b]);
        assert_eq!(sidebar.separate(home.today), Err(Error::NotATab));
    }

    #[test]
    fn a_tab_removed_from_its_split_goes_back_to_its_place_beside_its_neighbor() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b, c] = ["a", "b", "c"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let split = sidebar.split(b, a).unwrap();
        sidebar.split(c, b).unwrap();
        assert_eq!(sidebar.split_neighbor(a), Some((b, true)));
        assert_eq!(sidebar.split_neighbor(b), Some((a, false)));
        assert_eq!(sidebar.split_neighbor(split), None);
        // The middle tab, then the first: the split keeps its order.
        for tab in [b, a] {
            let (target, before) = sidebar.split_neighbor(tab).unwrap();
            sidebar.remove(tab).unwrap();
            let again = sidebar.open_tab(home.id, "again").unwrap();
            sidebar.split_beside(again, target, before).unwrap();
            assert_eq!(sidebar.split_neighbor(again), Some((target, before)));
        }
        // A split left with one tab comes back around it.
        let [x, y] = ["x", "y"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        sidebar.split(y, x).unwrap();
        let (target, before) = sidebar.split_neighbor(y).unwrap();
        sidebar.remove(y).unwrap();
        assert_eq!(sidebar.split_neighbor(x), None);
        let again = sidebar.open_tab(home.id, "y").unwrap();
        let split = sidebar.split_beside(again, target, before).unwrap();
        assert_eq!(children(&sidebar, split), [x, again]);
    }

    #[test]
    fn a_split_survives_saving_and_older_sessions_still_load() {
        let mut sidebar = Sidebar::default();
        let home = home(&sidebar);
        let [a, b] = ["a", "b"].map(|url| sidebar.open_tab(home.id, url).unwrap());
        let before = serde_json::to_string(&sidebar).unwrap();
        assert_eq!(serde_json::from_str::<Sidebar>(&before).unwrap(), sidebar);
        sidebar.split(b, a).unwrap();
        let json = serde_json::to_string(&sidebar).unwrap();
        assert_eq!(serde_json::from_str::<Sidebar>(&json).unwrap(), sidebar);
    }

    #[test]
    fn forgets_a_tab_another_window_moved_out_of_a_space() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let profile = sidebar.profiles()[0].id;
        let work = sidebar.create_space("Work", profile).unwrap();
        let tab = sidebar.open_tab(home, "https://a.test").unwrap();
        let favorite = sidebar.open_tab(home, "https://b.test").unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        sidebar.move_node(favorite, favorites, 0).unwrap();
        // One window shows the tab in Home, another shows Work.
        sidebar.select(home, tab).unwrap();
        let first = sidebar.view();
        sidebar.set_view(&sidebar.view_showing(work));
        // The other window's drag moves the tab into Work.
        let today = sidebar.space(work).unwrap().today;
        sidebar.move_node(tab, today, 0).unwrap();
        sidebar.set_view(&first);
        assert_eq!(sidebar.space(home).unwrap().selected, None);
        // A favorite of the Space's profile still shows in it.
        sidebar.select(home, favorite).unwrap();
        let first = sidebar.view();
        sidebar.set_view(&first);
        assert_eq!(sidebar.space(home).unwrap().selected, Some(favorite));
    }

    #[test]
    fn keeps_a_blank_window_space_unlisted_saved_and_apart() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let profile = sidebar.profiles()[0].id;
        let tab = sidebar.open_tab(home, "https://a.test").unwrap();
        let incognito = sidebar.open_incognito();
        let blank = sidebar.open_standalone(profile).unwrap();
        assert!(sidebar.open_standalone(ProfileId(9999)).is_err());
        let page = sidebar.open_tab(blank, "https://b.test").unwrap();
        assert!(sidebar.is_apart(blank));
        assert!(!sidebar.is_incognito(blank));
        assert_eq!(sidebar.profile_of(page), Some(profile));
        // Listed nowhere, before the incognito Spaces, and a Space created later is listed first.
        let work = sidebar.create_space("Work", profile).unwrap();
        assert_eq!(
            sidebar.spaces().iter().map(|s| s.id).collect::<Vec<_>>(),
            [home, work]
        );
        // Its window shows only it, and no other window shows it.
        sidebar.display(blank).unwrap();
        assert_eq!(sidebar.next_space(false), None);
        assert!(!sidebar.reaches(blank, home));
        assert!(!sidebar.reaches(home, blank));
        assert!(sidebar.reaches(blank, blank));
        assert!(sidebar.delete_space(blank).is_err());
        // Its tabs move to and from the other Spaces.
        let today = sidebar.space(home).unwrap().today;
        sidebar.move_node(page, today, 0).unwrap();
        let into = sidebar.space(blank).unwrap().today;
        sidebar.move_node(page, into, 0).unwrap();
        sidebar.move_node(tab, into, 1).unwrap();
        // Saved with its window, unlike the incognito one.
        let saved = sidebar.saved();
        assert!(saved.space(blank).unwrap().standalone);
        assert!(saved.space(incognito).is_err());
        // Gone with its window, its tabs archived.
        sidebar.close_standalone(blank, 7).unwrap();
        assert!(sidebar.space(blank).is_err());
        assert!(sidebar.node(page).is_none());
        let archived: Vec<_> = sidebar
            .archive()
            .iter()
            .map(|a| a.tab.url.as_str())
            .collect();
        assert_eq!(archived.len(), 2);
        assert!(archived.contains(&"https://b.test"));
        assert!(sidebar.close_standalone(home, 7).is_err());
        sidebar.check_invariants().unwrap();
    }

    #[test]
    fn takes_tabs_dragged_out_of_the_windows_into_a_blank_window() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let profile = sidebar.profiles()[0].id;
        let a = sidebar.open_tab(home, "https://a.test").unwrap();
        let b = sidebar.open_tab(home, "https://b.test").unwrap();
        let c = sidebar.open_tab(home, "https://c.test").unwrap();
        let split = sidebar.split(c, b).unwrap();
        sidebar.select(home, a).unwrap();
        // A tab and a split, carried by both of its tabs.
        let view = sidebar.take_into_standalone(&[a, b, c]).unwrap();
        let blank = sidebar.space_of(a).unwrap();
        assert!(sidebar.space(blank).unwrap().standalone);
        assert_eq!(sidebar.profile_of(a), Some(profile));
        assert_eq!(
            children(&sidebar, sidebar.space(blank).unwrap().today),
            [a, split]
        );
        assert_eq!(sidebar.space(home).unwrap().selected, None);
        sidebar.set_view(&view);
        assert_eq!(sidebar.displayed().id, blank);
        assert_eq!(sidebar.displayed().selected, Some(a));
        // Neither a favorite nor an incognito window's tab.
        let favorite = sidebar.open_tab(home, "https://d.test").unwrap();
        let favorites = sidebar.profiles()[0].favorites;
        sidebar.move_node(favorite, favorites, 0).unwrap();
        assert!(sidebar.take_into_standalone(&[favorite]).is_err());
        let incognito = sidebar.open_incognito();
        let secret = sidebar.open_tab(incognito, "https://secret.test").unwrap();
        assert_eq!(
            sidebar.take_into_standalone(&[secret]),
            Err(Error::Incognito)
        );
        assert!(sidebar.take_into_standalone(&[]).is_err());
    }

    #[test]
    fn keeps_an_incognito_space_unlisted_unsaved_and_apart() {
        let mut sidebar = Sidebar::default();
        let home = sidebar.spaces()[0].id;
        let tab = sidebar.open_tab(home, "https://a.test").unwrap();
        let incognito = sidebar.open_incognito();
        let secret = sidebar.open_tab(incognito, "https://secret.test").unwrap();
        assert!(sidebar.is_incognito(incognito));
        assert_eq!(sidebar.spaces().len(), 1);
        assert_eq!(sidebar.profiles().len(), 1);
        // A Space created later is listed before it.
        let work = sidebar
            .create_space("Work", sidebar.profiles()[0].id)
            .unwrap();
        assert_eq!(
            sidebar.spaces().iter().map(|s| s.id).collect::<Vec<_>>(),
            [home, work]
        );
        // Shown in its window, it has no neighbor and takes nothing in or out.
        sidebar.display(incognito).unwrap();
        assert_eq!(sidebar.next_space(false), None);
        assert_eq!(sidebar.space_at(1), Some(home));
        assert!(sidebar.move_to_space(tab, incognito).is_err());
        assert!(sidebar.move_to_space(secret, home).is_err());
        // Nor by a drag from another window.
        let (pinned, today) = (sidebar.spaces()[0].pinned, sidebar.spaces()[0].today);
        let into = sidebar.space(incognito).unwrap().today;
        assert_eq!(sidebar.move_node(tab, into, 0), Err(Error::Incognito));
        assert_eq!(sidebar.move_node(secret, pinned, 0), Err(Error::Incognito));
        assert_eq!(sidebar.split(tab, secret), Err(Error::Incognito));
        assert_eq!(sidebar.split(secret, tab), Err(Error::Incognito));
        assert_eq!(sidebar.duplicate(secret, today, 0), Err(Error::Incognito));
        assert_eq!(sidebar.space_of(tab), Some(home));
        assert_eq!(sidebar.space_of(secret), Some(incognito));
        assert!(sidebar.delete_space(incognito).is_err());
        assert!(sidebar.reaches(incognito, incognito));
        assert!(!sidebar.reaches(incognito, home));
        assert!(!sidebar.reaches(home, incognito));
        assert!(sidebar.reaches(home, work));
        // Never saved.
        let saved = sidebar.saved();
        assert!(
            saved
                .tabs()
                .all(|(_, tab)| tab.url != "https://secret.test")
        );
        assert_eq!(saved.spaces().len(), 2);
        assert!(saved.space(incognito).is_err());
        // Gone with its window.
        sidebar.close_incognito(incognito).unwrap();
        assert!(sidebar.node(secret).is_none());
        assert_eq!(sidebar.displayed().id, home);
        assert_eq!(sidebar, saved);
    }
}
