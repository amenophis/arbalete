//! What websites ask to use, like the camera or the location, in words, for the prompt that asks
//! the user (shell::permission_prompt) and the site controls.

use crate::engine::Permission;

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

/// What a site may have been allowed or blocked: every permission Chromium keeps a decision for.
pub fn remembered() -> Vec<Permission> {
    Permission::all()
        .into_iter()
        .filter(|permission| permission.remembered())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_each_permission_its_own_way() {
        let asks: Vec<_> = Permission::all()
            .into_iter()
            .map(|permission| capability(permission).asks)
            .collect();
        let distinct: std::collections::HashSet<_> = asks.iter().collect();
        assert_eq!(asks.len(), distinct.len());
    }
}
