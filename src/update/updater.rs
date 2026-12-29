//! Background update checks and user-triggered self-updates.
//!
//! Network requests, archive verification, extraction, and binary replacement all run through
//! `tokio::task::spawn_blocking` so the iced UI thread never blocks. Nothing is downloaded or
//! installed until the user clicks the install action in Settings.

use std::convert::Infallible;
use std::path::{Path, PathBuf};

use iced::Task;

use crate::{App, Message};

const REPO_OWNER: &str = "sebadio";
const REPO_NAME: &str = "bkmrk";
const BIN_NAME: &str = "bkmrk";
const BIN_PATH_IN_ARCHIVE: &str = if cfg!(windows) { "bkmrk.exe" } else { "bkmrk" };

/// Raw 32-byte zipsign public key embedded at compile time. It verifies the archive signature
/// before `self_update` extracts or replaces the running binary.
const ZIPSIGN_PUBLIC_KEY: self_update::VerifyingKey =
    *include_bytes!("../../packaging/zipsign.pub");

/// Whether this binary can safely update itself in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateSupport {
    Supported,
    MacOs,
    CargoInstall,
    PackageManager,
    Unknown,
}

impl UpdateSupport {
    pub(crate) fn is_supported(self) -> bool {
        matches!(self, Self::Supported)
    }

    /// User-facing explanation shown in Settings when in-app updates are disabled.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::Supported => "",
            Self::MacOs => {
                "In-app updates are unavailable on macOS. Download new releases from GitHub."
            }
            Self::CargoInstall => {
                "In-app updates are disabled for Cargo builds and cargo-installed binaries. Run your build or install command, or download a release to update."
            }
            Self::PackageManager => {
                "In-app updates are disabled for package-manager installs. Update bkmrk with the package manager or package that installed it."
            }
            Self::Unknown => {
                "In-app updates are unavailable because bkmrk couldn't locate its executable. Update bkmrk using the method that installed it."
            }
        }
    }
}

/// State of the in-app updater shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        error: Option<String>,
    },
    Installing {
        version: String,
    },
    Installed {
        version: String,
        error: Option<String>,
    },
    CheckFailed(String),
}

/// Outcome of a user-triggered update installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InstallOutcome {
    Installed(String),
    UpToDate,
}

/// Background results for update work. User actions are routed through `SettingsMessage`; these
/// messages only bring results back from worker threads to the UI thread.
#[derive(Debug, Clone)]
pub(crate) enum UpdateMessage {
    Checked {
        request: u64,
        result: Result<Option<String>, String>,
    },
    Installed(Result<InstallOutcome, String>),
    Restarted(Result<(), String>),
}

#[derive(Debug, Clone, Copy)]
enum UpdateAction {
    Check,
    Install,
}

/// Classify an executable path without touching the network or filesystem.
///
/// `target_os` is a parameter rather than `cfg!` so the path rules stay unit-testable on every
/// development host. `cargo_home` lets an explicit `CARGO_HOME` catch non-default cargo install
/// roots as well as the usual `~/.cargo/bin` layout.
pub(crate) fn install_support_for(
    exe: &Path,
    target_os: &str,
    cargo_home: Option<&Path>,
) -> UpdateSupport {
    if target_os == "macos" {
        return UpdateSupport::MacOs;
    }

    let normalized = normalize_path(exe, target_os);

    if let Some(cargo_home) = cargo_home {
        let cargo_home = normalize_path(cargo_home, target_os);
        let cargo_bin = format!("{}/bin/", cargo_home.trim_end_matches('/'));
        if !cargo_home.is_empty() && normalized.starts_with(&cargo_bin) {
            return UpdateSupport::CargoInstall;
        }
    }

    // Default `cargo install` location and `cargo run` / `cargo build` outputs.
    if normalized.starts_with(".cargo/bin/")
        || normalized.contains("/.cargo/bin/")
        || is_cargo_target_output(&normalized)
    {
        return UpdateSupport::CargoInstall;
    }

    if is_package_manager_path(&normalized, target_os) {
        return UpdateSupport::PackageManager;
    }

    UpdateSupport::Supported
}

pub(crate) fn current_install_support() -> UpdateSupport {
    let Ok(exe) = std::env::current_exe() else {
        return UpdateSupport::Unknown;
    };
    let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    install_support_for(&exe, std::env::consts::OS, cargo_home.as_deref())
}

fn normalize_path(path: &Path, target_os: &str) -> String {
    let mut normalized = path.to_string_lossy().replace('\\', "/");
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    if target_os == "windows" {
        normalized = normalized.to_ascii_lowercase();
    }
    normalized
}

fn is_cargo_target_output(normalized: &str) -> bool {
    let mut parts = normalized.split('/');
    let mut in_target = false;
    for part in &mut parts {
        if in_target && (part == "debug" || part == "release") {
            return true;
        }
        if part == "target" {
            in_target = true;
        }
    }
    false
}

fn is_package_manager_path(normalized: &str, target_os: &str) -> bool {
    if target_os == "windows" {
        return normalized.contains("/chocolatey/")
            || normalized.contains("/scoop/apps/")
            || normalized.contains("/windowsapps/")
            || normalized.contains("/winget/");
    }

    const SYSTEM_PREFIXES: &[&str] = &[
        "/usr/",
        "/bin/",
        "/sbin/",
        "/opt/",
        "/nix/store/",
        "/snap/",
        "/var/lib/flatpak/",
        "/app/",
    ];
    const PACKAGE_CONTAINS: &[&str] = &["/.linuxbrew/", "/homebrew/", "/flatpak/"];

    SYSTEM_PREFIXES
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
        || PACKAGE_CONTAINS
            .iter()
            .any(|fragment| normalized.contains(fragment))
}

fn configure_updater(
    install_path: &Path,
) -> Result<self_update::backends::github::Update, self_update::Error> {
    self_update::backends::github::Update::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name(BIN_NAME)
        .bin_path_in_archive(BIN_PATH_IN_ARCHIVE)
        .current_version(env!("CARGO_PKG_VERSION"))
        .bin_install_path(install_path)
        .show_download_progress(false)
        .no_confirm(true)
        .show_output(false)
        .check_install_path_writable(true)
        .update_strategy(self_update::UpdateStrategy::Latest)
        .verifying_keys([ZIPSIGN_PUBLIC_KEY])
        .build()
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|error| format!("Couldn't locate the running bkmrk executable: {error}"))
}

fn check_for_update() -> Result<Option<String>, String> {
    let exe = current_exe()?;
    let support = install_support_for(
        &exe,
        std::env::consts::OS,
        std::env::var_os("CARGO_HOME").map(PathBuf::from).as_deref(),
    );
    if !support.is_supported() {
        return Err(support.reason().to_string());
    }
    let updater = configure_updater(&exe)
        .map_err(|error| update_error_message(UpdateAction::Check, &error))?;
    let releases = updater
        .get_newer_releases()
        .map_err(|error| update_error_message(UpdateAction::Check, &error))?;
    Ok(releases
        .latest()
        .map(|release| release.version().to_string()))
}

fn install_update() -> Result<InstallOutcome, String> {
    let exe = current_exe()?;
    let support = install_support_for(
        &exe,
        std::env::consts::OS,
        std::env::var_os("CARGO_HOME").map(PathBuf::from).as_deref(),
    );
    if !support.is_supported() {
        return Err(support.reason().to_string());
    }
    let updater = configure_updater(&exe)
        .map_err(|error| update_error_message(UpdateAction::Install, &error))?;
    let status = updater
        .update_extended()
        .map_err(|error| update_error_message(UpdateAction::Install, &error))?;
    match status.updated_release() {
        Some(release) => Ok(InstallOutcome::Installed(release.version().to_string())),
        None => Ok(InstallOutcome::UpToDate),
    }
}

fn update_error_message(action: UpdateAction, error: &self_update::Error) -> String {
    use self_update::errors::Error;

    match error {
        Error::Transport(_) => match action {
            UpdateAction::Check => String::from(
                "Couldn't check for updates. Check your internet connection and try again.",
            ),
            UpdateAction::Install => String::from(
                "Couldn't download the update. Check your internet connection and try again; bkmrk was not changed.",
            ),
        },
        Error::RateLimited { .. } => {
            String::from("GitHub's update service is rate-limited right now. Try again later.")
        }
        Error::Signature(_) | Error::NoSignatures(_) => String::from(
            "The downloaded update failed signature verification and was not installed.",
        ),
        Error::InstallPathNotWritable { path, .. } => format!(
            "bkmrk can't update because {} isn't writable. Update with your package manager, reinstall, or move bkmrk to a writable folder.",
            path.display()
        ),
        Error::ArchiveVerificationRejected { .. } | Error::VerificationRejected { .. } => {
            String::from("The downloaded update failed verification and was not installed.")
        }
        Error::NotFound { .. } | Error::NoReleaseFound { .. } => match action {
            UpdateAction::Check => String::from("No update release is available yet."),
            UpdateAction::Install => String::from(
                "This update is no longer available for your platform; bkmrk was not changed.",
            ),
        },
        Error::Unauthorized { .. } => {
            String::from("GitHub rejected the update request. Try again later.")
        }
        Error::HttpStatus { .. } => {
            String::from("GitHub couldn't serve the update right now. Try again later.")
        }
        Error::InvalidAssetName { .. } => {
            String::from("The update release has an unsafe asset name and was not installed.")
        }
        _ => match action {
            UpdateAction::Check => format!("Couldn't check for updates: {error}"),
            UpdateAction::Install => {
                format!("Couldn't install the update; bkmrk was not changed: {error}")
            }
        },
    }
}

fn spawn_check(request: u64) -> Task<Message> {
    Task::perform(
        async move {
            let result = match tokio::task::spawn_blocking(check_for_update).await {
                Ok(result) => result,
                Err(error) => Err(format!("Couldn't check for updates: {error}")),
            };
            UpdateMessage::Checked { request, result }
        },
        Message::Update,
    )
}

fn spawn_install() -> Task<Message> {
    Task::perform(
        async move {
            let result = match tokio::task::spawn_blocking(install_update).await {
                Ok(result) => result,
                Err(error) => Err(format!(
                    "Couldn't install the update; bkmrk was not changed: {error}"
                )),
            };
            UpdateMessage::Installed(result)
        },
        Message::Update,
    )
}

fn spawn_restart() -> Task<Message> {
    Task::perform(
        async move {
            let result = match tokio::task::spawn_blocking(restart_application).await {
                Ok(Ok(never)) => match never {},
                Ok(Err(error)) => Err(error),
                Err(error) => Err(format!(
                    "Couldn't restart bkmrk: {error}. Quit and reopen it to use the update."
                )),
            };
            UpdateMessage::Restarted(result)
        },
        Message::Update,
    )
}

fn restart_application() -> Result<Infallible, String> {
    self_update::restart::restart().map_err(|error| {
        format!("Couldn't restart bkmrk: {error}. Quit and reopen it to use the update.")
    })
}

impl App {
    pub(crate) fn maybe_start_update_check(&mut self) -> Task<Message> {
        if !self.update_support.is_supported()
            || !self.settings.check_for_updates
            || !matches!(self.update_state, UpdateState::Idle)
        {
            return Task::none();
        }
        self.start_update_check()
    }

    pub(crate) fn start_update_check(&mut self) -> Task<Message> {
        if !self.update_support.is_supported() || !self.settings.check_for_updates {
            return Task::none();
        }
        if matches!(
            self.update_state,
            UpdateState::Checking | UpdateState::Installing { .. } | UpdateState::Installed { .. }
        ) {
            return Task::none();
        }
        self.update_check_seq = self.update_check_seq.wrapping_add(1);
        let request = self.update_check_seq;
        self.update_state = UpdateState::Checking;
        spawn_check(request)
    }

    pub(crate) fn set_update_checks_enabled(&mut self, enabled: bool) -> Task<Message> {
        if self.settings.check_for_updates == enabled {
            return Task::none();
        }
        self.settings.check_for_updates = enabled;
        self.persist_settings();
        if !enabled {
            self.update_check_seq = self.update_check_seq.wrapping_add(1);
            if matches!(
                self.update_state,
                UpdateState::Checking
                    | UpdateState::UpToDate
                    | UpdateState::Available { .. }
                    | UpdateState::CheckFailed(_)
            ) {
                self.update_state = UpdateState::Idle;
            }
            Task::none()
        } else {
            self.maybe_start_update_check()
        }
    }

    pub(crate) fn install_available_update(&mut self) -> Task<Message> {
        if !self.update_support.is_supported() {
            return Task::none();
        }
        let UpdateState::Available { version, error } = &mut self.update_state else {
            return Task::none();
        };
        *error = None;
        let version = version.clone();
        tracing::info!(version = %version, "installing update");
        self.update_state = UpdateState::Installing { version };
        spawn_install()
    }

    pub(crate) fn restart_to_apply(&mut self) -> Task<Message> {
        let UpdateState::Installed { error, .. } = &mut self.update_state else {
            return Task::none();
        };
        *error = None;
        let lock_released = self.instance_lock.take().is_some();
        if lock_released {
            self.restart_released_lock = true;
        }
        tracing::info!(lock_released, "restarting bkmrk to apply update");
        spawn_restart()
    }

    pub(crate) fn handle_update(&mut self, message: UpdateMessage) -> Task<Message> {
        match message {
            UpdateMessage::Checked { request, result } => {
                if request != self.update_check_seq
                    || !self.update_support.is_supported()
                    || !self.settings.check_for_updates
                {
                    return Task::none();
                }
                match result {
                    Ok(Some(version)) => {
                        tracing::info!(version = %version, "update available");
                        self.update_state = UpdateState::Available {
                            version,
                            error: None,
                        };
                    }
                    Ok(None) => {
                        tracing::info!("update check complete: up to date");
                        self.update_state = UpdateState::UpToDate;
                    }
                    Err(message) => {
                        tracing::warn!(error = %message, "update check failed");
                        self.update_state = UpdateState::CheckFailed(message);
                    }
                }
                Task::none()
            }
            UpdateMessage::Installed(result) => {
                let current_version =
                    match std::mem::replace(&mut self.update_state, UpdateState::Idle) {
                        UpdateState::Installing { version } => version,
                        other => {
                            self.update_state = other;
                            return Task::none();
                        }
                    };
                match result {
                    Ok(InstallOutcome::Installed(version)) => {
                        tracing::info!(
                            version = %version,
                            "update installed; restart required"
                        );
                        self.update_state = UpdateState::Installed {
                            version,
                            error: None,
                        };
                    }
                    Ok(InstallOutcome::UpToDate) => {
                        tracing::info!("update install found no newer release");
                        self.update_state = UpdateState::UpToDate;
                    }
                    Err(message) => {
                        tracing::warn!(error = %message, "update install failed");
                        self.update_state = UpdateState::Available {
                            version: current_version,
                            error: Some(message),
                        };
                    }
                }
                Task::none()
            }
            UpdateMessage::Restarted(result) => {
                if let Err(message) = result {
                    tracing::warn!(error = %message, "restart after update failed");
                    if self.restart_released_lock {
                        self.restart_released_lock = false;
                        match crate::storage::acquire_instance_lock(&self.paths) {
                            Ok(lock) => {
                                self.instance_lock = Some(lock);
                                tracing::info!("reacquired instance lock after failed restart");
                            }
                            Err(error) => {
                                tracing::warn!(
                                    error = %error,
                                    "couldn't reacquire the instance lock after restart failed"
                                );
                            }
                        }
                    }
                    if let UpdateState::Installed { error, .. } = &mut self.update_state {
                        *error = Some(message);
                    }
                }
                Task::none()
            }
        }
    }

    /// Compact sidebar affordance that opens Settings, where the actual user-triggered install or
    /// restart action lives.
    pub(crate) fn update_sidebar_badge(&self) -> Option<&'static str> {
        if self.show_settings {
            return None;
        }
        if matches!(self.update_state, UpdateState::Installed { .. }) {
            return Some("Restart to apply");
        }
        if !self.update_support.is_supported() || !self.settings.check_for_updates {
            return None;
        }
        match &self.update_state {
            UpdateState::Available { .. } => Some("Update available"),
            UpdateState::Installing { .. } => Some("Installing update…"),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use self_update::errors::Error;

    fn support(path: &str, target_os: &str) -> UpdateSupport {
        install_support_for(Path::new(path), target_os, None)
    }

    #[test]
    fn install_type_detection_allows_supported_user_and_portable_installs() {
        assert_eq!(
            support("/home/ada/.local/bin/bkmrk", "linux"),
            UpdateSupport::Supported
        );
        assert_eq!(
            support("/home/ada/Downloads/bkmrk/bkmrk", "linux"),
            UpdateSupport::Supported
        );
        assert_eq!(
            support(
                "C:/Users/ada/AppData/Local/Programs/bkmrk/bkmrk.exe",
                "windows"
            ),
            UpdateSupport::Supported
        );
        assert_eq!(
            support("C:/Users/ada/Downloads/bkmrk-portable/bkmrk.exe", "windows"),
            UpdateSupport::Supported
        );
    }

    #[test]
    fn install_type_detection_disables_macos_cargo_and_package_managers() {
        assert_eq!(
            support("/Applications/bkmrk.app/Contents/MacOS/bkmrk", "macos"),
            UpdateSupport::MacOs
        );
        assert_eq!(
            support("/home/ada/.cargo/bin/bkmrk", "linux"),
            UpdateSupport::CargoInstall
        );
        assert_eq!(
            support("/home/ada/Projects/bkmrk/target/debug/bkmrk", "linux"),
            UpdateSupport::CargoInstall
        );
        assert_eq!(
            support("/home/ada/Projects/bkmrk/target/release/bkmrk", "linux"),
            UpdateSupport::CargoInstall
        );
        assert_eq!(
            support("/usr/bin/bkmrk", "linux"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("/usr/local/bin/bkmrk", "linux"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("/opt/bkmrk/bkmrk", "linux"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("/app/bin/bkmrk", "linux"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("/snap/bkmrk/current/bin/bkmrk", "linux"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("C:/ProgramData/chocolatey/bin/bkmrk.exe", "windows"),
            UpdateSupport::PackageManager
        );
        assert_eq!(
            support("C:/Users/ada/scoop/apps/bkmrk/current/bkmrk.exe", "windows"),
            UpdateSupport::PackageManager
        );
    }

    #[test]
    fn install_type_detection_honors_explicit_cargo_home() {
        let support = install_support_for(
            Path::new("/srv/tools/bin/bkmrk"),
            "linux",
            Some(Path::new("/srv/tools")),
        );
        assert_eq!(support, UpdateSupport::CargoInstall);
    }

    #[test]
    fn update_error_messages_cover_common_failures() {
        let offline = Error::transport("offline");
        assert!(
            update_error_message(UpdateAction::Check, &offline).contains("internet connection")
        );
        assert!(update_error_message(UpdateAction::Install, &offline).contains("not changed"));

        let limited = Error::http_status_error(429, "https://api.github.com/repos/sebadio/bkmrk");
        assert!(matches!(limited, Error::RateLimited { .. }));
        assert!(update_error_message(UpdateAction::Check, &limited).contains("rate-limited"));

        let missing = Error::no_release_found();
        assert!(update_error_message(UpdateAction::Check, &missing).contains("No update"));

        let rejected = Error::verification_rejected("bad signature");
        assert!(update_error_message(UpdateAction::Install, &rejected).contains("not installed"));

        let read_only = Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "read-only",
        ));
        assert!(update_error_message(UpdateAction::Install, &read_only).contains("not changed"));
    }

    fn app_with_temp_paths(support: UpdateSupport) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let paths = crate::storage::Paths::new(
            root.join("config"),
            root.join("cache"),
            root.join("library"),
        );
        let (mut app, _startup_task) = App::new();
        app.loading = false;
        app.paths = paths;
        app.update_support = support;
        app.update_state = UpdateState::Idle;
        app.update_check_seq = 0;
        (dir, app)
    }

    #[test]
    fn update_check_is_disabled_and_support_is_gated() {
        let (_dir, mut app) = app_with_temp_paths(UpdateSupport::Supported);
        app.settings.check_for_updates = false;
        let _ = app.maybe_start_update_check();
        assert_eq!(app.update_state, UpdateState::Idle);
        assert_eq!(app.update_check_seq, 0);

        let (_dir, mut app) = app_with_temp_paths(UpdateSupport::CargoInstall);
        app.settings.check_for_updates = true;
        let _ = app.maybe_start_update_check();
        assert_eq!(app.update_state, UpdateState::Idle);
        assert_eq!(app.update_check_seq, 0);
        assert_eq!(app.update_sidebar_badge(), None);
        let _ = app.install_available_update();
        assert_eq!(app.update_state, UpdateState::Idle);
    }

    #[test]
    fn update_state_tracks_available_install_and_restart_failure() {
        let (_dir, mut app) = app_with_temp_paths(UpdateSupport::Supported);
        app.settings.check_for_updates = true;
        let _ = app.maybe_start_update_check();
        assert_eq!(app.update_state, UpdateState::Checking);
        assert_eq!(app.update_check_seq, 1);

        let _ = app.handle_update(UpdateMessage::Checked {
            request: 0,
            result: Ok(Some(String::from("9.9.9"))),
        });
        assert_eq!(app.update_state, UpdateState::Checking);

        let _ = app.handle_update(UpdateMessage::Checked {
            request: 1,
            result: Ok(Some(String::from("9.9.9"))),
        });
        assert_eq!(
            app.update_state,
            UpdateState::Available {
                version: String::from("9.9.9"),
                error: None,
            }
        );
        assert_eq!(app.update_sidebar_badge(), Some("Update available"));

        let _ = app.install_available_update();
        assert_eq!(
            app.update_state,
            UpdateState::Installing {
                version: String::from("9.9.9"),
            }
        );
        assert_eq!(app.update_sidebar_badge(), Some("Installing update…"));

        let _ = app.handle_update(UpdateMessage::Installed(Ok(InstallOutcome::Installed(
            String::from("9.9.9"),
        ))));
        assert_eq!(
            app.update_state,
            UpdateState::Installed {
                version: String::from("9.9.9"),
                error: None,
            }
        );
        assert_eq!(app.update_sidebar_badge(), Some("Restart to apply"));

        let _ = app.handle_update(UpdateMessage::Restarted(Err(String::from(
            "restart failed",
        ))));
        assert_eq!(
            app.update_state,
            UpdateState::Installed {
                version: String::from("9.9.9"),
                error: Some(String::from("restart failed")),
            }
        );
    }

    #[test]
    fn restart_releases_instance_lock_and_reacquires_on_failure() {
        let (_dir, mut app) = app_with_temp_paths(UpdateSupport::Supported);
        app.instance_lock = Some(crate::storage::acquire_instance_lock(&app.paths).unwrap());
        app.update_state = UpdateState::Installed {
            version: String::from("9.9.9"),
            error: None,
        };

        let _ = app.restart_to_apply();
        assert!(app.instance_lock.is_none());
        assert!(app.restart_released_lock);
        let probe = crate::storage::acquire_instance_lock(&app.paths)
            .expect("restart should release the lock before spawning the new process");
        drop(probe);

        let _ = app.handle_update(UpdateMessage::Restarted(Err(String::from(
            "restart failed",
        ))));
        assert!(!app.restart_released_lock);
        assert!(app.instance_lock.is_some());
        assert!(crate::storage::acquire_instance_lock(&app.paths).is_err());
        drop(app);
    }

    #[test]
    fn disabling_update_checks_persists_and_clears_pending_result() {
        let (_dir, mut app) = app_with_temp_paths(UpdateSupport::Supported);
        app.settings.check_for_updates = true;
        app.update_state = UpdateState::Available {
            version: String::from("9.9.9"),
            error: None,
        };

        let _ = app.set_update_checks_enabled(false);
        assert!(!app.settings.check_for_updates);
        assert_eq!(app.update_state, UpdateState::Idle);
        assert!(
            !crate::storage::load_settings(&app.paths)
                .unwrap()
                .check_for_updates
        );

        app.settings.check_for_updates = true;
        app.update_state = UpdateState::CheckFailed(String::from("offline"));
        let _ = app.handle_update(UpdateMessage::Checked {
            request: 0,
            result: Ok(Some(String::from("9.9.9"))),
        });
        assert_eq!(
            app.update_state,
            UpdateState::CheckFailed(String::from("offline"))
        );

        app.update_state = UpdateState::Installing {
            version: String::from("9.9.9"),
        };
        app.settings.check_for_updates = false;
        let _ = app.handle_update(UpdateMessage::Installed(Ok(InstallOutcome::Installed(
            String::from("9.9.9"),
        ))));
        assert!(matches!(app.update_state, UpdateState::Installed { .. }));
        assert_eq!(app.update_sidebar_badge(), Some("Restart to apply"));
    }
}
