//! What websites ask to use, like the camera or the location: Chromium's requests, which the
//! app asks the user about, and the content settings Chromium keeps a site's decision in.

use super::Page;
use crate::shell;
use cef::{
    ContentSettingTypes as Setting, ContentSettingValues, MediaAccessPermissionTypes as Media,
    PermissionRequestTypes as Request, *,
};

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

/// What each of Chromium's permission requests asks.
const REQUESTS: &[(Request, Permission)] = &[
    (Request::CAMERA_STREAM, Permission::Camera),
    (Request::MIC_STREAM, Permission::Microphone),
    (Request::CAMERA_PAN_TILT_ZOOM, Permission::CameraPanTiltZoom),
    (Request::GEOLOCATION, Permission::Geolocation),
    (Request::NOTIFICATIONS, Permission::Notifications),
    (Request::CLIPBOARD, Permission::Clipboard),
    (Request::MIDI_SYSEX, Permission::MidiSysex),
    (Request::STORAGE_ACCESS, Permission::StorageAccess),
    (
        Request::TOP_LEVEL_STORAGE_ACCESS,
        Permission::TopLevelStorageAccess,
    ),
    (Request::DISK_QUOTA, Permission::DiskQuota),
    (Request::LOCAL_FONTS, Permission::LocalFonts),
    (Request::IDLE_DETECTION, Permission::IdleDetection),
    (Request::WINDOW_MANAGEMENT, Permission::WindowManagement),
    (Request::MULTIPLE_DOWNLOADS, Permission::MultipleDownloads),
    (Request::KEYBOARD_LOCK, Permission::KeyboardLock),
    (Request::POINTER_LOCK, Permission::PointerLock),
    (
        Request::PROTECTED_MEDIA_IDENTIFIER,
        Permission::ProtectedMedia,
    ),
    (
        Request::REGISTER_PROTOCOL_HANDLER,
        Permission::ProtocolHandlers,
    ),
    (Request::AR_SESSION, Permission::AugmentedReality),
    (Request::VR_SESSION, Permission::VirtualReality),
    (Request::HAND_TRACKING, Permission::HandTracking),
    (
        Request::CAPTURED_SURFACE_CONTROL,
        Permission::CapturedSurfaceControl,
    ),
    (Request::IDENTITY_PROVIDER, Permission::IdentityProvider),
    (Request::AMBIENT_LOGIN, Permission::AmbientLogin),
    (
        Request::WEB_APP_INSTALLATION,
        Permission::WebAppInstallation,
    ),
    (Request::FILE_SYSTEM_ACCESS, Permission::FileSystemAccess),
    (Request::LOCAL_NETWORK, Permission::LocalNetwork),
    (
        Request::LOCAL_NETWORK_ACCESS_DEPRECATED,
        Permission::LocalNetwork,
    ),
    (Request::LOOPBACK_NETWORK, Permission::LoopbackNetwork),
    (Request::SENSORS, Permission::Sensors),
];

/// What a request for media asks: the camera and the microphone, or the screen, with its sound
/// or without.
const MEDIA: &[(Media, Permission)] = &[
    (Media::DEVICE_VIDEO_CAPTURE, Permission::Camera),
    (Media::DEVICE_AUDIO_CAPTURE, Permission::Microphone),
    (Media::DESKTOP_VIDEO_CAPTURE, Permission::Screen),
    (Media::DESKTOP_AUDIO_CAPTURE, Permission::Screen),
];

impl Permission {
    /// The content setting Chromium keeps a site's decision in, or none, for what is asked each
    /// time, like sharing the screen.
    fn setting(self) -> Option<Setting> {
        Some(match self {
            Self::Camera => Setting::MEDIASTREAM_CAMERA,
            Self::Microphone => Setting::MEDIASTREAM_MIC,
            Self::CameraPanTiltZoom => Setting::CAMERA_PAN_TILT_ZOOM,
            Self::Geolocation => Setting::GEOLOCATION,
            Self::Notifications => Setting::NOTIFICATIONS,
            Self::Clipboard => Setting::CLIPBOARD_READ_WRITE,
            Self::MidiSysex => Setting::MIDI_SYSEX,
            Self::StorageAccess => Setting::STORAGE_ACCESS,
            Self::TopLevelStorageAccess => Setting::TOP_LEVEL_STORAGE_ACCESS,
            Self::LocalFonts => Setting::LOCAL_FONTS,
            Self::IdleDetection => Setting::IDLE_DETECTION,
            Self::WindowManagement => Setting::WINDOW_MANAGEMENT,
            Self::MultipleDownloads => Setting::AUTOMATIC_DOWNLOADS,
            Self::KeyboardLock => Setting::KEYBOARD_LOCK,
            Self::PointerLock => Setting::POINTER_LOCK,
            Self::ProtocolHandlers => Setting::PROTOCOL_HANDLERS,
            Self::AugmentedReality => Setting::AR,
            Self::VirtualReality => Setting::VR,
            Self::HandTracking => Setting::HAND_TRACKING,
            Self::CapturedSurfaceControl => Setting::CAPTURED_SURFACE_CONTROL,
            Self::IdentityProvider => Setting::FEDERATED_IDENTITY_API,
            Self::AmbientLogin => Setting::FEDERATED_IDENTITY_AUTO_REAUTHN_PERMISSION,
            Self::WebAppInstallation => Setting::WEB_APP_INSTALLATION,
            Self::FileSystemAccess => Setting::FILE_SYSTEM_WRITE_GUARD,
            Self::LocalNetwork => Setting::LOCAL_NETWORK,
            Self::LoopbackNetwork => Setting::LOOPBACK_NETWORK,
            Self::Sensors => Setting::SENSORS,
            // Chromium keeps no setting for these; on macOS, it never asks for protected media.
            Self::Screen | Self::DiskQuota | Self::ProtectedMedia => return None,
        })
    }

    /// Whether Chromium keeps a site's decision on it, rather than asking each time.
    pub fn remembered(self) -> bool {
        self.setting().is_some()
    }

    /// What names it to the interface and back (from_id).
    pub fn id(self) -> u32 {
        self.setting().map_or(0, |setting| setting.get_raw())
    }

    pub fn from_id(id: u32) -> Option<Self> {
        Self::all().into_iter().find(|permission| {
            permission
                .setting()
                .is_some_and(|setting| setting.get_raw() == id)
        })
    }

    /// Every permission, once, in the order of Chromium's requests.
    pub fn all() -> Vec<Self> {
        REQUESTS
            .iter()
            .map(|(_, permission)| *permission)
            .chain([Self::Screen])
            .fold(Vec::new(), distinct)
    }
}

/// What a permission prompt asks for, `requested` combining Chromium's request types.
fn prompted(requested: u32) -> Vec<Permission> {
    REQUESTS
        .iter()
        .filter(|(request, _)| requested & request.get_raw() != 0)
        .map(|(_, permission)| *permission)
        .fold(Vec::new(), distinct)
}

/// What a request for media asks for, `requested` combining Chromium's media types.
fn media(requested: u32) -> Vec<Permission> {
    MEDIA
        .iter()
        .filter(|(media, _)| requested & media.get_raw() != 0)
        .map(|(_, permission)| *permission)
        .fold(Vec::new(), distinct)
}

/// Adds `permission` to `list`, unless already there.
fn distinct(mut list: Vec<Permission>, permission: Permission) -> Vec<Permission> {
    if !list.contains(&permission) {
        list.push(permission);
    }
    list
}

/// A page's request for media: the camera and the microphone, or the screen.
#[derive(Clone)]
pub struct MediaRequest {
    callback: MediaAccessCallback,
    requested: u32,
}

impl MediaRequest {
    pub fn asks(&self) -> Vec<Permission> {
        media(self.requested)
    }

    /// Whether it asks to share the screen, a window or a tab.
    pub fn screen(&self) -> bool {
        self.requested & Media::DESKTOP_VIDEO_CAPTURE.get_raw() != 0
    }

    /// Whether it asks to share the screen's sound too.
    pub fn screen_sound(&self) -> bool {
        self.requested & Media::DESKTOP_AUDIO_CAPTURE.get_raw() != 0
    }

    /// Allows all it asks for, or none.
    pub fn allow(&self, allow: bool) {
        self.callback.cont(if allow { self.requested } else { 0 });
    }

    /// Allows sharing the screen, with its sound or without.
    pub fn share(&self, sound: bool) {
        let sound_off = if sound {
            0
        } else {
            Media::DESKTOP_AUDIO_CAPTURE.get_raw()
        };
        self.callback.cont(self.requested & !sound_off);
    }
}

/// Chromium's prompt for other permissions.
#[derive(Clone)]
pub struct PromptRequest {
    id: u64,
    requested: u32,
    callback: PermissionPromptCallback,
}

impl PromptRequest {
    /// What Chromium names it by, which it takes back by (shell::permission_prompt_dismissed).
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn asks(&self) -> Vec<Permission> {
        prompted(self.requested)
    }

    /// Whether it asks for nothing `other` did not ask for.
    pub fn within(&self, other: &PromptRequest) -> bool {
        self.requested & !other.requested == 0
    }

    /// Accepts or denies it; none ignores it.
    pub fn answer(&self, allow: Option<bool>) {
        self.callback.cont(match allow {
            Some(true) => PermissionRequestResult::ACCEPT,
            Some(false) => PermissionRequestResult::DENY,
            None => PermissionRequestResult::IGNORE,
        });
    }
}

/// A site's decision on a permission, kept in its profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Block,
    /// Asked when needed: no decision.
    Ask,
}

impl Page {
    /// The decision the page's profile keeps for `origin` on `permission`, or its default without
    /// an origin; none for a permission asked each time.
    pub fn decision(self, origin: Option<&str>, permission: Permission) -> Option<Decision> {
        let setting = permission.setting()?;
        let context = self.host()?.request_context()?;
        let origin = origin.map(CefString::from);
        let value = context.content_setting(origin.as_ref(), origin.as_ref(), setting);
        Some(if value == ContentSettingValues::ALLOW {
            Decision::Allow
        } else if value == ContentSettingValues::BLOCK {
            Decision::Block
        } else {
            Decision::Ask
        })
    }

    /// Keeps a decision for `origin` on `permission` in the page's profile, where it keeps one.
    pub fn decide(self, origin: &str, permission: Permission, decision: Decision) {
        let (Some(setting), Some(context)) = (
            permission.setting(),
            self.host().and_then(|host| host.request_context()),
        ) else {
            return;
        };
        let value = match decision {
            Decision::Allow => ContentSettingValues::ALLOW,
            Decision::Block => ContentSettingValues::BLOCK,
            Decision::Ask => ContentSettingValues::DEFAULT,
        };
        let origin = CefString::from(origin);
        context.set_content_setting(Some(&origin), Some(&origin), setting, value);
    }
}

// Asks the user before a site uses the camera, the microphone, the screen or anything else
// Chromium guards (shell::permission_prompt): CEF denies them all otherwise.
wrap_permission_handler! {
    pub(super) struct Permissions {}

    impl PermissionHandler {
        fn on_request_media_access_permission(&self, browser: Option<&mut Browser>, _frame: Option<&mut Frame>, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut MediaAccessCallback>) -> i32 {
            let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
            let origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let request = MediaRequest { callback: callback.clone(), requested: requested_permissions };
            shell::media_requested(Page::of(browser), origin, request).into()
        }

        fn on_show_permission_prompt(&self, browser: Option<&mut Browser>, prompt_id: u64, requesting_origin: Option<&CefString>, requested_permissions: u32, callback: Option<&mut PermissionPromptCallback>) -> i32 {
            let (Some(browser), Some(callback)) = (browser, callback) else { return 0 };
            let origin = requesting_origin.map(CefString::to_string).unwrap_or_default();
            let request = PromptRequest { id: prompt_id, requested: requested_permissions, callback: callback.clone() };
            shell::permission_prompt(Page::of(browser), origin, request).into()
        }

        /// Chromium took the prompt back, as its page navigated or closed.
        fn on_dismiss_permission_prompt(&self, _browser: Option<&mut Browser>, prompt_id: u64, _result: PermissionRequestResult) {
            shell::permission_prompt_dismissed(prompt_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_in_the_order_people_expect() {
        let requested = Request::MIC_STREAM.get_raw() | Request::CAMERA_STREAM.get_raw();
        assert_eq!(
            prompted(requested),
            [Permission::Camera, Permission::Microphone]
        );
        assert_eq!(
            prompted(Request::GEOLOCATION.get_raw()),
            [Permission::Geolocation]
        );
    }

    #[test]
    fn knows_every_request_chromium_can_make() {
        // Each bit Chromium defines, up to its last request type.
        let last = Request::AMBIENT_LOGIN.get_raw();
        for bit in (0..32)
            .map(|shift| 1u32 << shift)
            .take_while(|bit| *bit <= last)
        {
            assert_eq!(prompted(bit).len(), 1, "request type {bit}");
        }
    }

    #[test]
    fn asks_for_media_once_each() {
        let screen =
            Media::DESKTOP_VIDEO_CAPTURE.get_raw() | Media::DESKTOP_AUDIO_CAPTURE.get_raw();
        assert_eq!(media(screen), [Permission::Screen]);
        let call = Media::DEVICE_AUDIO_CAPTURE.get_raw() | Media::DEVICE_VIDEO_CAPTURE.get_raw();
        assert_eq!(media(call), [Permission::Camera, Permission::Microphone]);
    }

    #[test]
    fn names_each_remembered_permission_by_its_own_id() {
        let remembered: Vec<_> = Permission::all()
            .into_iter()
            .filter(|permission| permission.remembered())
            .collect();
        for permission in &remembered {
            assert_eq!(Permission::from_id(permission.id()), Some(*permission));
        }
        assert!(remembered.contains(&Permission::Camera));
        assert!(!remembered.contains(&Permission::Screen));
    }
}
