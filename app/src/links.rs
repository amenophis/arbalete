//! The links other apps ask Arbalete to open, which both engines share.

/// Whether a link another app sends may open: a web page or a file, never an internal page like
/// `chrome://` that only the user may open.
pub fn opens_from_another_app(url: &str) -> bool {
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "file"))
}

#[cfg(test)]
mod tests {
    use super::opens_from_another_app;

    #[test]
    fn opens_only_web_pages_and_files() {
        assert!(opens_from_another_app("https://example.com/"));
        assert!(opens_from_another_app("HTTP://example.com/"));
        assert!(opens_from_another_app("file:///Users/me/page.html"));
        assert!(!opens_from_another_app("chrome://settings"));
        assert!(!opens_from_another_app("arb://settings"));
        assert!(!opens_from_another_app(
            "devtools://devtools/bundled/inspector.html"
        ));
        assert!(!opens_from_another_app("javascript:alert(1)"));
        assert!(!opens_from_another_app("example.com"));
    }
}
