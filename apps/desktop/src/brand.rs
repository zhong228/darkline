//! The product's name and identifiers: the one place they are spelled. Everything else
//! (window title, app menu, state folders, bundle and package scripts) derives from these. See
//! AGENTS.md before renaming.

/// Display name: window title, app menu, bundle name.
pub const NAME: &str = "简极Office";

/// Reverse-DNS identifier: the macOS bundle identifier, the Linux app id (Wayland `app_id`,
/// X11 `WM_CLASS`, the .desktop file and icon names), and the folder id for config, state and
/// caches (`rune::dirs::AppDirs`).
pub const BUNDLE_ID: &str = "com.jianji.pdf";

/// Prefix for environment variables the app reads (`READER_TRACE`): generic, so a rename never
/// touches them.
pub const ENV_PREFIX: &str = "READER";

/// Where About's links go.
pub const WEBSITE: &str = "https://github.com/zhong228/jianji.PDF";
pub const SOURCE: &str = "https://github.com/zhong228/jianji.PDF";

/// Who makes it, as About's foot names it, and where its wordmark goes.
pub const MAKER: &str = "简极Office";
pub const MAKER_URL: &str = "https://github.com/zhong228";

/// ASCII identifier used by the update protocol (which only accepts lowercase letters,
/// digits and '-'; the Chinese display name cannot be used there).
pub const PROTOCOL_APP: &str = "jianji";

pub fn env_var(suffix: &str) -> String {
    format!("{ENV_PREFIX}_{suffix}")
}
