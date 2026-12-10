//! The closed tabs, which may be reopened where they were, until the app quits. Both engines keep
//! them.

use arbalete_core::sidebar::{NodeId, ProfileId, Sidebar, Tab};
use std::time::SystemTime;

/// How many closed tabs may be reopened, the oldest dropped beyond: Chromium's cap, which Arc's
/// keeps.
pub const MAX_CLOSED: usize = 25;

/// A closed tab, which may be reopened.
pub struct Closed {
    /// What it was while open, for the tabs closed beside it; unknown for those closed together.
    pub id: Option<NodeId>,
    pub tab: Tab,
    pub profile: ProfileId,
    pub at: SystemTime,
    /// The tab of its split it goes back beside, and whether before it.
    pub beside: Option<(NodeId, bool)>,
    /// The folder or section it goes back into, out of a split, and its index there.
    pub place: Option<(NodeId, usize)>,
}

impl Closed {
    /// The open tab `tab`, about to close.
    pub fn closing(sidebar: &mut Sidebar, tab: NodeId) -> Option<Self> {
        Some(Self {
            id: Some(tab),
            profile: sidebar.profile_of(tab)?,
            at: SystemTime::now(),
            beside: sidebar.split_neighbor(tab),
            place: sidebar.place_of(tab),
            tab: sidebar.tab_mut(tab)?.clone(),
        })
    }

    /// A tab of `profile` closed with others at `at`, which keeps no place.
    pub fn together(tab: Tab, profile: ProfileId, at: SystemTime) -> Self {
        Self {
            id: None,
            tab,
            profile,
            at,
            beside: None,
            place: None,
        }
    }

    /// Opens it again, and tells its new tab: back in its split, beside the tab it showed with
    /// while that one is open, like Arc's; else back in its folder or section at its index; else
    /// in the displayed Space.
    pub fn reopen(self, sidebar: &mut Sidebar) -> NodeId {
        let shown = sidebar.displayed().id;
        // An incognito window and the others never show each other's tabs.
        let beside = self.beside.and_then(|(target, before)| {
            let space = sidebar.space_of(target)?;
            sidebar
                .reaches(shown, space)
                .then_some((space, target, before))
        });
        // Else back where it was, like Arc's, while that folder or section is left.
        let place = self.place.and_then(|(parent, index)| {
            let space = sidebar.space_of(parent)?;
            sidebar
                .reaches(shown, space)
                .then_some((space, parent, index))
        });
        let space = beside
            .map(|(space, ..)| space)
            .or(place.map(|(space, ..)| space))
            .unwrap_or(shown);
        let tab = match place {
            Some((_, parent, index)) => {
                sidebar.add_tab_at(parent, index, &self.tab.url, &self.tab.title)
            }
            None => sidebar.open_tab(space, &self.tab.url),
        }
        .expect("a known Space or folder");
        if let Some((_, target, before)) = beside {
            // A split already full takes it as a row of its own.
            let _ = sidebar.split_beside(tab, target, before);
        }
        // Another profile has not cached its icon: its page sends it as it loads.
        let same_profile = sidebar.profile_of_space(space) == Some(self.profile);
        let reopened = sidebar.tab_mut(tab).expect("just opened");
        reopened.title = self.tab.title;
        // A pinned tab goes back to the url it saved, not the one it was on.
        if reopened.saved_url.is_some() && self.tab.saved_url.is_some() {
            reopened.saved_url = self.tab.saved_url;
        }
        if same_profile {
            reopened.favicon = self.tab.favicon;
        }
        tab
    }
}

/// Keeps tabs just closed, the last one at the end, dropping the oldest beyond [`MAX_CLOSED`].
pub fn keep(closed: &mut Vec<Closed>, tabs: impl IntoIterator<Item = Closed>) {
    closed.extend(tabs);
    let over = closed.len().saturating_sub(MAX_CLOSED);
    closed.drain(..over);
}

/// Takes out the closed tab of this rank from the last closed one.
pub fn take(closed: &mut Vec<Closed>, rank: usize) -> Option<Closed> {
    let index = closed.len().checked_sub(rank + 1)?;
    Some(closed.remove(index))
}

/// How many tabs closed last, at the same time.
pub fn last_together(closed: &[Closed]) -> usize {
    let last = closed.last().map(|closed| closed.at);
    let together = closed.iter().rev();
    together
        .take_while(|closed| Some(closed.at) == last)
        .count()
}

/// Makes the tabs closed since `since` closed at the same time, which ⌘Z reopens together.
pub fn join(closed: &mut [Closed], since: SystemTime) {
    let mut together = closed.iter_mut().rev().take_while(|c| c.at >= since);
    if let Some(last) = together.next() {
        let at = last.at;
        together.for_each(|closed| closed.at = at);
    }
}

/// The closed tab `from` is open again as `to`: the tabs closed beside it go back beside it.
pub fn reopened(closed: &mut [Closed], from: NodeId, to: NodeId) {
    for other in closed {
        if let Some((target, _)) = &mut other.beside
            && *target == from
        {
            *target = to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_closed_tabs_dropping_the_oldest() {
        let mut sidebar = Sidebar::default();
        let space = sidebar.displayed().id;
        let mut kept = Vec::new();
        for i in 0..30 {
            let url = format!("https://example.com/{i}");
            let tab = sidebar.open_tab(space, &url).unwrap();
            keep(&mut kept, Closed::closing(&mut sidebar, tab));
        }
        assert_eq!(kept.len(), MAX_CLOSED);
        assert_eq!(kept[0].tab.url, "https://example.com/5");
        let last = take(&mut kept, 0).unwrap();
        assert_eq!(last.tab.url, "https://example.com/29");
    }

    #[test]
    fn reopens_a_tab_where_it_was_and_those_closed_together_at_once() {
        let mut sidebar = Sidebar::default();
        let space = sidebar.displayed().id;
        let today = sidebar.displayed().today;
        let tabs: Vec<_> = ["a", "b", "c"]
            .map(|name| format!("https://{name}.example/"))
            .iter()
            .map(|url| sidebar.open_tab(space, url).unwrap())
            .collect();
        let order = sidebar.node(today).unwrap().children.clone();
        let mut kept = Vec::new();
        let since = SystemTime::now();
        for tab in [tabs[1], tabs[0]] {
            keep(&mut kept, Closed::closing(&mut sidebar, tab));
            sidebar.remove(tab).unwrap();
        }
        join(&mut kept, since);
        assert_eq!(last_together(&kept), 2);
        take(&mut kept, 0).unwrap().reopen(&mut sidebar);
        let back = take(&mut kept, 0).unwrap().reopen(&mut sidebar);
        assert!(take(&mut kept, 0).is_none());
        let children = &sidebar.node(today).unwrap().children;
        let was = order.iter().position(|&tab| tab == tabs[1]);
        assert_eq!(children.iter().position(|&tab| tab == back), was);
    }
}
