//! How a window's sidebar shows: what its toggle leads to, and an empty Space. Both engines follow
//! it.

/// The sidebar sits beside the page, or is hidden: then a strip at the window's left edge
/// reveals it above the page while the pointer is over it. Beside an empty Space's panel, it
/// floats instead of hiding. For this session only.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SidebarMode {
    Shown,
    Hidden,
    Revealed,
    Floating,
}

impl SidebarMode {
    /// The mode the sidebar toggle leads to. A Space without a tab shows an empty panel, which has
    /// nothing to grow into: the sidebar floats beside it instead of hiding.
    pub fn toggled(self, has_tab: bool) -> Self {
        match self {
            Self::Shown if has_tab => Self::Hidden,
            Self::Shown => Self::Floating,
            _ => Self::Shown,
        }
    }

    /// The mode once the displayed Space shows a tab, or none: like Arc's, beside an empty Space's
    /// panel, the hidden sidebar floats; once a tab shows, it hides again.
    pub fn beside(self, has_tab: bool) -> Self {
        match self {
            Self::Hidden | Self::Revealed if !has_tab => Self::Floating,
            Self::Floating if has_tab => Self::Hidden,
            mode => mode,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SidebarMode::{Floating, Hidden, Revealed, Shown};

    #[test]
    fn the_toggle_hides_the_sidebar_beside_a_page_and_floats_it_beside_an_empty_panel() {
        assert_eq!(Shown.toggled(true), Hidden);
        assert_eq!(Shown.toggled(false), Floating);
        for mode in [Hidden, Revealed, Floating] {
            assert_eq!(mode.toggled(true), Shown);
            assert_eq!(mode.toggled(false), Shown);
        }
    }

    #[test]
    fn the_hidden_sidebar_floats_beside_an_empty_panel_until_a_tab_shows() {
        assert_eq!(Hidden.beside(false), Floating);
        assert_eq!(Revealed.beside(false), Floating);
        assert_eq!(Floating.beside(true), Hidden);
        for mode in [Shown, Hidden, Revealed] {
            assert_eq!(mode.beside(true), mode);
        }
        assert_eq!(Shown.beside(false), Shown);
    }
}
