//! Launcher's updater: app-update with Launcher's identity.
//!
//! launcher.exe calls [`at_launch`] when it opens a window; on an installed copy that writes
//! `system.toml` beside it if it isn't there and starts `launcher-update.exe --background`, which
//! waits a little and checks Launcher's GitHub releases at most once a day. See app-update's README.

/// Launcher, as its updater knows it. Every value comes from `product.json` (build.rs).
pub static APP: app_update::App = app_update::App {
    name: env!("LAUNCHER_PRODUCT_NAME"),
    version: env!("LAUNCHER_VERSION"),
    homepage: env!("LAUNCHER_HOMEPAGE"),
    asset: env!("LAUNCHER_UPDATE_ASSET"),
    updater: env!("LAUNCHER_UPDATE_EXE"),
};

/// Starts the updater in the background, off the calling thread. Does nothing on a dev build, off
/// Windows, or where `system.toml` turns updates off.
pub fn at_launch() {
    app_update::at_launch(&APP);
}
