//! What websites ask to use, like the camera or the location, in words, for the prompt that asks
//! the user (shell::permission_prompt, chrome::permission_prompt) and the site controls.

/// Something a site asks to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    Camera,
    Microphone,
    /// Sharing the screen, a window or a tab, which is asked each time.
    Screen,
    CameraPanTiltZoom,
    Geolocation,
    Notifications,
    Clipboard,
    MidiSysex,
    StorageAccess,
    TopLevelStorageAccess,
    DiskQuota,
    LocalFonts,
    IdleDetection,
    WindowManagement,
    MultipleDownloads,
    KeyboardLock,
    PointerLock,
    ProtectedMedia,
    ProtocolHandlers,
    AugmentedReality,
    VirtualReality,
    HandTracking,
    CapturedSurfaceControl,
    IdentityProvider,
    AmbientLogin,
    WebAppInstallation,
    FileSystemAccess,
    LocalNetwork,
    LoopbackNetwork,
    Sensors,
}

impl Permission {
    /// The permission Chromium names `key` (`PermissionKeyForRequestType`), for the //chrome
    /// engine's prompt.
    #[cfg_attr(not(feature = "chrome"), allow(dead_code))]
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "camera_stream" => Self::Camera,
            "mic_stream" => Self::Microphone,
            "camera_pan_tilt_zoom" => Self::CameraPanTiltZoom,
            "geolocation" => Self::Geolocation,
            "notifications" => Self::Notifications,
            "clipboard" => Self::Clipboard,
            "midi_sysex" => Self::MidiSysex,
            "storage_access" => Self::StorageAccess,
            "disk_quota" => Self::DiskQuota,
            "local_fonts" => Self::LocalFonts,
            "idle_detection" => Self::IdleDetection,
            "window_management" => Self::WindowManagement,
            "multiple_downloads" => Self::MultipleDownloads,
            "keyboard_lock" => Self::KeyboardLock,
            "pointer_lock" => Self::PointerLock,
            "protected_media_identifier" => Self::ProtectedMedia,
            "register_protocol_handler" => Self::ProtocolHandlers,
            "ar_session" => Self::AugmentedReality,
            "vr_session" => Self::VirtualReality,
            "hand_tracking" => Self::HandTracking,
            "captured_surface_control" => Self::CapturedSurfaceControl,
            "identity_provider" => Self::IdentityProvider,
            "ambient_login" => Self::AmbientLogin,
            "web_app_installation" => Self::WebAppInstallation,
            "file_system" => Self::FileSystemAccess,
            "local_network" => Self::LocalNetwork,
            "loopback_network" => Self::LoopbackNetwork,
            "sensors" => Self::Sensors,
            _ => return None,
        })
    }
}

/// How a permission reads.
#[derive(Debug, PartialEq)]
pub struct Capability {
    /// What the prompt lists under "<site> wants to".
    pub asks: &'static str,
    /// A symbol of SF Symbols, beside it.
    pub symbol: &'static str,
}

const fn words(asks: &'static str, symbol: &'static str) -> Capability {
    Capability { asks, symbol }
}

/// How `permission` reads.
pub fn capability(permission: Permission) -> Capability {
    match permission {
        Permission::Camera => words("Use your camera", "video"),
        Permission::Microphone => words("Use your microphone", "mic"),
        Permission::Screen => words("Share your screen", "rectangle.on.rectangle"),
        Permission::CameraPanTiltZoom => words("Move your camera", "move.3d"),
        Permission::Geolocation => words("Know your location", "location"),
        Permission::Notifications => words("Send notifications", "bell"),
        Permission::Clipboard => words("See what you copy", "doc.on.clipboard"),
        Permission::MidiSysex => words("Control your MIDI devices", "pianokeys"),
        Permission::StorageAccess => words("Use its cookies here", "puzzlepiece"),
        Permission::TopLevelStorageAccess => {
            words("Let related sites use their cookies", "puzzlepiece")
        }
        Permission::DiskQuota => words("Store more data on this Mac", "internaldrive"),
        Permission::LocalFonts => words("Use your fonts", "textformat"),
        Permission::IdleDetection => words(
            "Know when you are using this Mac",
            "person.crop.circle.badge.clock",
        ),
        Permission::WindowManagement => {
            words("Manage windows on your displays", "macwindow.on.rectangle")
        }
        Permission::MultipleDownloads => words("Download multiple files", "arrow.down.circle"),
        Permission::KeyboardLock => words("Take over your keyboard", "keyboard"),
        Permission::PointerLock => words("Lock your pointer", "cursorarrow"),
        Permission::ProtectedMedia => words("Play protected content", "play.rectangle"),
        Permission::ProtocolHandlers => words("Open some links", "link"),
        Permission::AugmentedReality => words("Use augmented reality", "arkit"),
        Permission::VirtualReality => words("Use virtual reality", "visionpro"),
        Permission::HandTracking => words("Track your hands", "hand.raised"),
        Permission::CapturedSurfaceControl => {
            words("Scroll and zoom what you share", "hand.point.up.left")
        }
        Permission::IdentityProvider => words("Sign you in with an account", "person.badge.key"),
        Permission::AmbientLogin => words("Sign you in automatically", "person.badge.key"),
        Permission::WebAppInstallation => words("Install web apps", "app.badge"),
        Permission::FileSystemAccess => words("Edit files on this Mac", "folder"),
        Permission::LocalNetwork => words("Connect to devices on your network", "network"),
        Permission::LoopbackNetwork => words("Connect to apps on this Mac", "desktopcomputer"),
        Permission::Sensors => words("Use your motion sensors", "gyroscope"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_each_permission_chromium_asks_for_once() {
        let keys = [
            "camera_stream",
            "mic_stream",
            "camera_pan_tilt_zoom",
            "geolocation",
            "notifications",
            "clipboard",
            "midi_sysex",
            "storage_access",
            "disk_quota",
            "local_fonts",
            "idle_detection",
            "window_management",
            "multiple_downloads",
            "keyboard_lock",
            "pointer_lock",
            "protected_media_identifier",
            "register_protocol_handler",
            "ar_session",
            "vr_session",
            "hand_tracking",
            "captured_surface_control",
            "identity_provider",
            "ambient_login",
            "web_app_installation",
            "file_system",
            "local_network",
            "loopback_network",
            "sensors",
        ];
        let named: Vec<_> = keys
            .iter()
            .filter_map(|key| Permission::from_key(key))
            .collect();
        let distinct: std::collections::HashSet<_> = named.iter().collect();
        assert_eq!((named.len(), distinct.len()), (keys.len(), keys.len()));
        assert_eq!(Permission::from_key("unknown"), None);
    }
}
