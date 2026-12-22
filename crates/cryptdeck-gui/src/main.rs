// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

rust_i18n::i18n!("locales", fallback = "en");

mod appimage;
mod autolock;
mod autostart;
mod memory;
mod signature;
mod store;
mod style;
mod tray;
mod update;

use std::ffi::OsStr;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use cryptdeck_core::{Backend, Error, MountRequest, MountedVolume, MAX_PIM};
use iced::event::{self, Event};
use iced::keyboard::{self, key::Named, Key};
use iced::theme::Mode;
use iced::widget::{
    button, checkbox, column, container, operation, row, scrollable, space, text, text_input,
    Column, Row,
};
use iced::{window, Alignment, Element, Length, Size, Subscription, Task, Theme};
use rust_i18n::t;
use secrecy::SecretString;
use style::{ThemePref, Tone, SEMIBOLD};
use zeroize::Zeroizing;

const VERACRYPT_DOWNLOAD: &str = "https://www.veracrypt.fr/en/Downloads.html";
const PASSWORD_ID: &str = "password";
/// First update check after starting, then how often to look again.
const UPDATE_FIRST_CHECK: std::time::Duration = std::time::Duration::from_secs(60);
const UPDATE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);
/// Matches the desktop file and Flatpak ID, so desktops (especially on
/// Wayland) show the right icon and name for the window.
#[cfg(target_os = "linux")]
const APP_ID: &str = "io.github.m411s.Cryptdeck";
/// 64×64 RGBA, rendered from `assets/cryptdeck.svg`.
const ICON_RGBA: &[u8] = include_bytes!("../../../assets/icon-64.rgba");

fn main() -> iced::Result {
    #[cfg(target_os = "linux")]
    stop_handle_inheritance();
    #[cfg(unix)]
    {
        memory::disable_core_dumps();
        store::tighten_permissions();
    }
    select_language();
    // A daemon keeps running with no window open, so closing the window can
    // leave Cryptdeck in the system tray. Without a tray, closing quits.
    iced::daemon(App::boot, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .run()
}

/// Keep the file handles Cryptdeck was started with from reaching the
/// programs it starts. The AppImage runtime leaves one open on its mount
/// (not close-on-exec), so without this the copy started after an update, or
/// a file manager opened with **Open**, keeps the old mount and its runtime
/// process alive after Cryptdeck quits. Standard input, output and error
/// stay inherited.
#[cfg(target_os = "linux")]
fn stop_handle_inheritance() {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let fds: Vec<i32> = entries
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .filter(|&fd| fd > 2)
        .collect();
    for fd in fds {
        // SAFETY: only changes the close-on-exec flag; on a handle that has
        // been closed since (read_dir's own), fcntl just fails.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

/// Use the system language if there's a translation for it, else English.
/// `CRYPTDECK_LANG` (e.g. `de` or `en`) overrides the system setting.
fn select_language() {
    let wanted = std::env::var("CRYPTDECK_LANG")
        .ok()
        .or_else(sys_locale::get_locale)
        .unwrap_or_default();
    let lang = wanted
        .split(['-', '_', '.'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let available = rust_i18n::available_locales!();
    let chosen = if available.iter().any(|l| *l == lang) {
        lang.as_str()
    } else {
        "en"
    };
    rust_i18n::set_locale(chosen);
}

fn window_settings() -> window::Settings {
    window::Settings {
        size: Size::new(760.0, 620.0),
        min_size: Some(Size::new(560.0, 420.0)),
        icon: window::icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok(),
        // We decide what closing means: hide to the tray, or quit.
        exit_on_close_request: false,
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: APP_ID.into(),
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

struct App {
    backend: Arc<dyn Backend>,
    backend_state: BackendState,
    /// Volumes the user has added, remembered between runs.
    saved: Vec<PathBuf>,
    mounted: Vec<MountedVolume>,
    /// The inline unlock form, if one is open.
    unlock: Option<UnlockForm>,
    busy: Option<Busy>,
    notice: Option<Notice>,
    drop_hover: bool,
    /// The operating system's light or dark mode, followed when the
    /// theme preference is "System".
    system_mode: Mode,
    /// The main window, while it's open.
    window: Option<window::Id>,
    /// The system tray, if the desktop has one.
    tray: Option<tray::Handle>,
    /// What the tray currently shows.
    tray_state: tray::State,
    settings: store::Settings,
    /// The same settings, shared with the auto-lock watcher threads.
    autolock: Arc<autolock::Settings>,
    autolock_status: AutoLockStatus,
    /// The system waits for Cryptdeck before it goes to sleep.
    sleep_delay: bool,
    show_settings: bool,
    /// A newer release, once a check has found one.
    update: Option<update::Release>,
    update_status: UpdateStatus,
    /// The release the user chose "Later" for; automatic checks don't
    /// bring it back.
    update_dismissed: Option<String>,
}

#[derive(PartialEq)]
enum UpdateStatus {
    Idle,
    Checking,
    Installing,
    /// A check the user asked for found nothing new.
    UpToDate,
    Failed(String),
}

enum AutoLockStatus {
    Starting,
    Ready {
        screen_lock: bool,
    },
    Unavailable,
    /// Locking asks for an admin password, so it can't happen unattended.
    NeedsPassword,
}

enum BackendState {
    Checking,
    Ready(String),
    Missing,
    /// udisks needs a one-time change to recognise VeraCrypt volumes.
    NeedsSetup,
    /// That change is being made (the admin password dialog may be open).
    SettingUp,
    Broken(String),
}

enum Busy {
    Unlocking(PathBuf),
    Locking(PathBuf),
    LockingAll,
}

enum Notice {
    Success(String),
    Error(String),
}

struct UnlockForm {
    volume: PathBuf,
    password: Password,
    show_password: bool,
    advanced: bool,
    pim: String,
    keyfiles: Vec<PathBuf>,
    read_only: bool,
    hidden: bool,
    mount_point: String,
    error: Option<String>,
}

impl UnlockForm {
    fn new(volume: PathBuf) -> Self {
        Self {
            volume,
            password: Password::default(),
            show_password: false,
            advanced: false,
            pim: String::new(),
            keyfiles: Vec::new(),
            read_only: false,
            hidden: false,
            mount_point: String::new(),
            error: None,
        }
    }

    /// Turn the form into a request. The password is copied into a
    /// `SecretString`, which is zeroized on drop.
    fn request(&self) -> Result<MountRequest, String> {
        let pim = match self.pim.trim() {
            "" => None,
            p => match p.parse::<u32>() {
                Ok(n) if n <= MAX_PIM => Some(n),
                _ => return Err(t!("pim_range", max = MAX_PIM).into()),
            },
        };
        let mount_point = match self.mount_point.trim() {
            "" => None,
            m => Some(PathBuf::from(m)),
        };
        let request = MountRequest {
            volume: self.volume.clone(),
            mount_point,
            password: SecretString::from(self.password.0.as_str()),
            pim,
            keyfiles: self.keyfiles.clone(),
            read_only: self.read_only,
            hidden: self.hidden,
        };
        if cfg!(windows) {
            request.validate_for_prompt()
        } else {
            request.validate()
        }
        .map_err(|e| e.to_string())?;
        Ok(request)
    }
}

/// The password as typed. Zeroized when replaced or dropped, and redacted
/// from `Debug` output, since iced's debug tooling formats messages with
/// `{:?}`. iced's text input keeps its own copy while editing, which we
/// can't wipe; see README.
#[derive(Clone, Default)]
struct Password(Zeroizing<String>);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password([redacted])")
    }
}

#[derive(Debug, Clone)]
enum CheckError {
    Missing,
    SetupNeeded,
    Other(String),
}

#[derive(Debug, Clone)]
enum Message {
    Checked(Result<String, CheckError>),
    Recheck,
    Refresh,
    Refreshed(Result<Vec<MountedVolume>, String>),
    WindowFocused,
    FileHovered,
    FilesHoveredLeft,
    FileDropped(PathBuf),

    AddVolume,
    VolumePicked(Option<PathBuf>),
    Forget(PathBuf),

    StartUnlock(PathBuf),
    CancelUnlock,
    PasswordChanged(Password),
    ToggleShowPassword,
    ToggleAdvanced,
    PimChanged(String),
    ReadOnlyToggled(bool),
    HiddenToggled(bool),
    AddKeyfiles,
    KeyfilesPicked(Vec<PathBuf>),
    RemoveKeyfile(usize),
    MountPointChanged(String),
    BrowseMountPoint,
    MountPointPicked(Option<PathBuf>),
    Unlock,
    /// The bool is true when unlocking failed because setup is needed.
    Unlocked(PathBuf, Result<(), String>, bool),

    Lock(MountedVolume),
    LockAll,
    Locked(Result<(), String>),
    Open(PathBuf),
    GetVeraCrypt,
    RunSetup,
    SetupDone(Result<(), String>),
    DismissNotice,
    WindowOpened,
    CloseRequested(window::Id),
    Tray(tray::Update),
    AutoLock(autolock::Event),
    ToggleSettings,
    LockOnSleepToggled(bool),
    LockOnScreenLockToggled(bool),
    StartAtLoginToggled(bool),
    SystemTheme(Mode),
    ThemePicked(ThemePref),
    CheckForUpdatesToggled(bool),
    /// Time for an automatic update check.
    UpdateTick,
    CheckForUpdates,
    /// The bool is true when the user asked for this check.
    UpdateChecked(bool, Result<Option<update::Release>, String>),
    InstallUpdate,
    UpdateInstalled(Result<PathBuf, String>),
    OpenReleasePage,
    DismissUpdate,
}

/// One row in the volume list: a saved volume, a mounted one, or both.
struct Entry<'a> {
    path: &'a Path,
    saved: bool,
    mounted: Option<&'a MountedVolume>,
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let mut settings = store::load_settings();
        // For this run only; picking a theme in the app saves it.
        match std::env::var("CRYPTDECK_THEME").as_deref() {
            Ok("dark") => settings.theme = ThemePref::Dark,
            Ok("light") => settings.theme = ThemePref::Light,
            _ => {}
        }
        let mut app = App {
            backend: cryptdeck_core::default_backend(),
            backend_state: BackendState::Checking,
            saved: store::load(),
            mounted: Vec::new(),
            unlock: None,
            busy: None,
            notice: None,
            drop_hover: false,
            system_mode: Mode::None,
            window: None,
            tray: None,
            tray_state: tray::State::default(),
            settings,
            autolock: Arc::new(autolock::Settings::new(
                settings.lock_on_sleep,
                settings.lock_on_screen_lock,
            )),
            autolock_status: AutoLockStatus::Starting,
            sleep_delay: true,
            show_settings: false,
            update: None,
            update_status: UpdateStatus::Idle,
            update_dismissed: None,
        };
        update::delete_leftovers();
        let (autolock_tx, autolock_rx) = iced::futures::channel::mpsc::unbounded();
        autolock::start(app.backend.clone(), app.autolock.clone(), autolock_tx);
        // Started at login: stay in the tray. If there turns out to be no
        // tray, `handle_tray` opens the window so Cryptdeck isn't invisible.
        let background = std::env::args().any(|a| a == autostart::BACKGROUND_FLAG);
        let open = if background {
            Task::none()
        } else {
            let (id, open) = window::open(window_settings());
            app.window = Some(id);
            open.map(|_| Message::WindowOpened)
        };
        // Keep the autostart entry pointing at wherever this copy lives now.
        if app.settings.start_at_login && autostart::supported() {
            if let Err(e) = autostart::set(true) {
                eprintln!("cryptdeck: couldn't refresh the autostart entry: {e}");
            }
        }
        let tasks = Task::batch([
            open,
            app.check(),
            update_ticks(),
            Task::done(Message::Refresh),
            Task::run(autolock_rx, Message::AutoLock),
            iced::system::theme().map(Message::SystemTheme),
        ]);
        (app, tasks)
    }

    fn title(&self, _window: window::Id) -> String {
        "Cryptdeck".into()
    }

    /// Light or dark as picked in Settings; "System" follows the OS.
    /// `CRYPTDECK_THEME=light` or `dark` picks one for a single run.
    fn theme(&self, _window: window::Id) -> Option<Theme> {
        Some(self.settings.theme.resolve(self.system_mode))
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            window_events(),
            window::close_requests().map(Message::CloseRequested),
            tray::subscription().map(Message::Tray),
            iced::system::theme_changes().map(Message::SystemTheme),
        ])
    }

    fn check(&self) -> Task<Message> {
        let b = self.backend.clone();
        Task::perform(
            run_blocking(move || {
                b.check().map_err(|e| match e {
                    Error::NotInstalled(_) => CheckError::Missing,
                    Error::SetupNeeded => CheckError::SetupNeeded,
                    e => CheckError::Other(e.to_string()),
                })
            }),
            |r| Message::Checked(r.unwrap_or_else(|e| Err(CheckError::Other(e)))),
        )
    }

    fn refresh(&self) -> Task<Message> {
        let b = self.backend.clone();
        Task::perform(
            background(move || {
                // Canonical paths so they match the saved list.
                Ok(b.list()?
                    .into_iter()
                    .map(|mut v| {
                        v.volume = v.volume.canonicalize().unwrap_or(v.volume);
                        v
                    })
                    .collect())
            }),
            Message::Refreshed,
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.handle(message);
        self.sync_tray();
        task
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Checked(result) => {
                self.backend_state = match result {
                    Ok(version) => BackendState::Ready(version),
                    Err(CheckError::Missing) => BackendState::Missing,
                    Err(CheckError::SetupNeeded) => BackendState::NeedsSetup,
                    Err(CheckError::Other(e)) => BackendState::Broken(e),
                };
                Task::none()
            }
            Message::Recheck => {
                self.backend_state = BackendState::Checking;
                Task::batch([self.check(), self.refresh()])
            }
            Message::Refresh | Message::WindowFocused => self.refresh(),
            Message::Refreshed(Ok(volumes)) => {
                self.mounted = volumes;
                Task::none()
            }
            Message::Refreshed(Err(e)) => {
                // When the backend itself is unavailable, the banner explains.
                if matches!(self.backend_state, BackendState::Ready(_)) {
                    self.notice = Some(Notice::Error(t!("list_failed", error = e).into()));
                }
                Task::none()
            }
            Message::FileHovered => {
                self.drop_hover = true;
                Task::none()
            }
            Message::FilesHoveredLeft => {
                self.drop_hover = false;
                Task::none()
            }
            Message::FileDropped(path) => {
                self.drop_hover = false;
                self.add_volume(path)
            }

            Message::AddVolume => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title(t!("dialog.choose_volume"))
                        .pick_file()
                        .await
                        .map(|f| f.path().to_path_buf())
                },
                Message::VolumePicked,
            ),
            Message::VolumePicked(Some(path)) => self.add_volume(path),
            Message::VolumePicked(None) => Task::none(),
            Message::Forget(path) => {
                self.saved.retain(|p| p != &path);
                if self.unlock.as_ref().is_some_and(|f| f.volume == path) {
                    self.unlock = None;
                }
                self.persist();
                Task::none()
            }

            Message::StartUnlock(path) => self.open_unlock_form(path),
            Message::CancelUnlock => {
                if !matches!(self.busy, Some(Busy::Unlocking(_))) {
                    self.unlock = None;
                }
                Task::none()
            }
            Message::PasswordChanged(p) => {
                if let Some(f) = &mut self.unlock {
                    f.password = p;
                    f.error = None;
                }
                Task::none()
            }
            Message::ToggleShowPassword => {
                if let Some(f) = &mut self.unlock {
                    f.show_password = !f.show_password;
                }
                operation::focus(PASSWORD_ID)
            }
            Message::ToggleAdvanced => {
                if let Some(f) = &mut self.unlock {
                    f.advanced = !f.advanced;
                }
                Task::none()
            }
            Message::PimChanged(p) => {
                if let Some(f) = &mut self.unlock {
                    if p.chars().all(|c| c.is_ascii_digit()) && p.len() <= 7 {
                        f.pim = p;
                    }
                }
                Task::none()
            }
            Message::ReadOnlyToggled(ro) => {
                if let Some(f) = &mut self.unlock {
                    f.read_only = ro;
                }
                Task::none()
            }
            Message::HiddenToggled(hidden) => {
                if let Some(f) = &mut self.unlock {
                    f.hidden = hidden;
                }
                Task::none()
            }
            Message::AddKeyfiles => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title(t!("dialog.add_keyfiles"))
                        .pick_files()
                        .await
                        .map(|fs| fs.iter().map(|f| f.path().to_path_buf()).collect())
                        .unwrap_or_default()
                },
                Message::KeyfilesPicked,
            ),
            Message::KeyfilesPicked(files) => {
                if let Some(f) = &mut self.unlock {
                    for file in files {
                        if !f.keyfiles.contains(&file) {
                            f.keyfiles.push(file);
                        }
                    }
                }
                Task::none()
            }
            Message::RemoveKeyfile(i) => {
                if let Some(f) = &mut self.unlock {
                    if i < f.keyfiles.len() {
                        f.keyfiles.remove(i);
                    }
                }
                Task::none()
            }
            Message::MountPointChanged(m) => {
                if let Some(f) = &mut self.unlock {
                    f.mount_point = m;
                }
                Task::none()
            }
            Message::BrowseMountPoint => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title(t!("dialog.choose_folder"))
                        .pick_folder()
                        .await
                        .map(|f| f.path().to_path_buf())
                },
                Message::MountPointPicked,
            ),
            Message::MountPointPicked(path) => {
                if let (Some(f), Some(p)) = (&mut self.unlock, path) {
                    f.mount_point = p.display().to_string();
                }
                Task::none()
            }
            Message::Unlock => {
                if self.busy.is_some() {
                    return Task::none();
                }
                let Some(form) = &mut self.unlock else {
                    return Task::none();
                };
                if !self.backend.supports_mount_point() {
                    form.mount_point.clear();
                }
                let request = match form.request() {
                    Ok(r) => r,
                    Err(e) => {
                        form.error = Some(e);
                        return Task::none();
                    }
                };
                form.error = None;
                let path = form.volume.clone();
                self.busy = Some(Busy::Unlocking(path.clone()));
                self.notice = None;
                let b = self.backend.clone();
                Task::perform(run_blocking(move || b.mount(&request)), move |r| {
                    let setup_needed = matches!(r, Ok(Err(Error::SetupNeeded)));
                    let r = r.and_then(|r| r.map_err(|e| e.to_string()));
                    Message::Unlocked(path.clone(), r, setup_needed)
                })
            }
            Message::Unlocked(path, result, setup_needed) => {
                self.busy = None;
                if setup_needed {
                    // Show the banner with the button the message mentions.
                    self.backend_state = BackendState::NeedsSetup;
                }
                let refresh = self.refresh();
                match result {
                    Ok(()) => {
                        // Dropping the form zeroizes the password.
                        if self.unlock.as_ref().is_some_and(|f| f.volume == path) {
                            self.unlock = None;
                        }
                        self.notice = Some(Notice::Success(
                            t!("notice.unlocked", name = display_name(&path)).into(),
                        ));
                        refresh
                    }
                    Err(e) => match self.unlock.as_mut().filter(|f| f.volume == path) {
                        Some(form) => {
                            form.error = Some(e);
                            Task::batch([
                                refresh,
                                operation::focus(PASSWORD_ID),
                                operation::select_all(PASSWORD_ID),
                            ])
                        }
                        None => {
                            self.notice = Some(Notice::Error(e));
                            refresh
                        }
                    },
                }
            }

            Message::Lock(volume) => {
                if self.busy.is_some() {
                    return Task::none();
                }
                self.busy = Some(Busy::Locking(volume.volume.clone()));
                self.notice = None;
                let name = display_name(&volume.volume);
                let b = self.backend.clone();
                Task::perform(background(move || b.dismount(&volume)), move |r| {
                    Message::Locked(
                        r.map_err(|e| t!("notice.lock_failed", name = name, error = e).into()),
                    )
                })
            }
            Message::LockAll => {
                if self.busy.is_some() {
                    return Task::none();
                }
                self.busy = Some(Busy::LockingAll);
                self.notice = None;
                let b = self.backend.clone();
                Task::perform(background(move || b.dismount_all()), Message::Locked)
            }
            Message::Locked(result) => {
                let what = match self.busy.take() {
                    Some(Busy::Locking(path)) => {
                        t!("notice.locked", name = display_name(&path)).into()
                    }
                    _ => t!("notice.all_locked").into(),
                };
                self.notice = Some(match result {
                    Ok(()) => Notice::Success(what),
                    Err(e) => Notice::Error(e),
                });
                self.refresh()
            }
            Message::Open(path) => {
                if let Err(e) = open_external(path.as_os_str()) {
                    self.notice = Some(Notice::Error(
                        t!("notice.open_failed", path = path.display(), error = e).into(),
                    ));
                }
                Task::none()
            }
            Message::GetVeraCrypt => {
                if let Err(e) = open_external(OsStr::new(VERACRYPT_DOWNLOAD)) {
                    self.notice = Some(Notice::Error(
                        t!("notice.browser_failed", error = e, url = VERACRYPT_DOWNLOAD).into(),
                    ));
                }
                Task::none()
            }
            Message::RunSetup => {
                if matches!(self.backend_state, BackendState::SettingUp) {
                    return Task::none();
                }
                self.backend_state = BackendState::SettingUp;
                self.notice = None;
                let b = self.backend.clone();
                Task::perform(background(move || b.setup()), Message::SetupDone)
            }
            Message::SetupDone(result) => {
                self.backend_state = BackendState::NeedsSetup;
                match result {
                    Ok(()) => {
                        // Clear a stale "set up first" error in the form.
                        if let Some(form) = &mut self.unlock {
                            form.error = None;
                        }
                        self.notice = Some(Notice::Success(t!("notice.setup_done").into()));
                        Task::batch([self.check(), self.refresh()])
                    }
                    Err(e) => {
                        self.notice =
                            Some(Notice::Error(t!("notice.setup_failed", error = e).into()));
                        Task::none()
                    }
                }
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            Message::WindowOpened => Task::none(),
            Message::CloseRequested(id) => {
                if self.tray.is_none() {
                    return iced::exit();
                }
                // Keep running in the tray. Drop any half-typed password.
                if !matches!(self.busy, Some(Busy::Unlocking(_))) {
                    self.unlock = None;
                }
                self.drop_hover = false;
                self.window = None;
                window::close(id)
            }
            Message::Tray(update) => self.handle_tray(update),
            Message::AutoLock(event) => match event {
                autolock::Event::Ready { screen_lock } => {
                    self.autolock_status = AutoLockStatus::Ready { screen_lock };
                    Task::none()
                }
                autolock::Event::Unavailable(reason) => {
                    eprintln!("cryptdeck: automatic locking unavailable: {reason}");
                    self.autolock_status = AutoLockStatus::Unavailable;
                    Task::none()
                }
                autolock::Event::NeedsPassword => {
                    self.autolock_status = AutoLockStatus::NeedsPassword;
                    Task::none()
                }
                autolock::Event::SleepDelay(works) => {
                    self.sleep_delay = works;
                    Task::none()
                }
                autolock::Event::Locked {
                    reason,
                    count,
                    error,
                } => {
                    self.unlock = None;
                    self.notice = Some(match error {
                        None => Notice::Success(autolock::describe(reason, count)),
                        Some(e) => Notice::Error(t!("notice.autolock_failed", error = e).into()),
                    });
                    self.refresh()
                }
            },
            Message::ToggleSettings => {
                self.show_settings = !self.show_settings;
                Task::none()
            }
            Message::LockOnSleepToggled(on) => {
                self.settings.lock_on_sleep = on;
                self.autolock.on_sleep.store(on, Ordering::Relaxed);
                self.persist_settings();
                Task::none()
            }
            Message::LockOnScreenLockToggled(on) => {
                self.settings.lock_on_screen_lock = on;
                self.autolock.on_screen_lock.store(on, Ordering::Relaxed);
                self.persist_settings();
                Task::none()
            }
            Message::StartAtLoginToggled(on) => {
                match autostart::set(on) {
                    Ok(()) => {
                        self.settings.start_at_login = on;
                        self.persist_settings();
                    }
                    Err(e) => {
                        self.notice = Some(Notice::Error(
                            t!("notice.autostart_failed", error = e).into(),
                        ));
                    }
                }
                Task::none()
            }
            Message::SystemTheme(mode) => {
                self.system_mode = mode;
                Task::none()
            }
            Message::ThemePicked(pref) => {
                if self.settings.theme != pref {
                    self.settings.theme = pref;
                    self.persist_settings();
                }
                Task::none()
            }
            Message::CheckForUpdatesToggled(on) => {
                self.settings.check_for_updates = on;
                self.persist_settings();
                if on {
                    self.check_for_update(false)
                } else {
                    Task::none()
                }
            }
            Message::UpdateTick => {
                if self.settings.check_for_updates {
                    self.check_for_update(false)
                } else {
                    Task::none()
                }
            }
            Message::CheckForUpdates => self.check_for_update(true),
            Message::UpdateChecked(manual, result) => {
                if self.update_status == UpdateStatus::Installing {
                    return Task::none();
                }
                self.update_status = UpdateStatus::Idle;
                match result {
                    Ok(Some(release)) => {
                        if manual {
                            self.update_dismissed = None;
                        }
                        if self.update.as_ref().map(|r| &r.version) != Some(&release.version) {
                            update::log(&format!("found {}", release.version));
                        }
                        self.update = Some(release);
                    }
                    Ok(None) => {
                        self.update = None;
                        if manual {
                            self.update_status = UpdateStatus::UpToDate;
                        }
                    }
                    Err(e) => {
                        // Being offline isn't worth bothering anyone about
                        // unless they asked.
                        eprintln!("cryptdeck: update check failed: {e}");
                        update::log(&format!(
                            "{} check failed: {e}",
                            if manual { "manual" } else { "automatic" }
                        ));
                        if manual {
                            self.update_status = UpdateStatus::Failed(e);
                        }
                    }
                }
                Task::none()
            }
            Message::InstallUpdate => {
                let Some(release) = self.update.clone() else {
                    return Task::none();
                };
                if self.busy.is_some() || self.update_status == UpdateStatus::Installing {
                    return Task::none();
                }
                self.update_status = UpdateStatus::Installing;
                Task::perform(run_blocking(move || update::install(&release)), |r| {
                    Message::UpdateInstalled(r.and_then(|r| r))
                })
            }
            Message::UpdateInstalled(Ok(program)) => {
                // Unlocked volumes stay unlocked; the new copy picks them up.
                match update::relaunch(&program, self.window.is_none()) {
                    Ok(()) => iced::exit(),
                    Err(e) => {
                        update::log(&format!("installed, but restarting failed: {e}"));
                        self.update = None;
                        self.update_status = UpdateStatus::Idle;
                        self.notice = Some(Notice::Success(
                            t!("update.installed_restart", error = e).into(),
                        ));
                        Task::none()
                    }
                }
            }
            Message::UpdateInstalled(Err(e)) => {
                let version = self.update.as_ref().map_or("?", |r| r.version.as_str());
                update::log(&format!("installing {version} failed: {e}"));
                self.update_status = UpdateStatus::Idle;
                let log = update::log_path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                self.notice = Some(Notice::Error(
                    t!("update.failed", error = e, log = log).into(),
                ));
                Task::none()
            }
            Message::OpenReleasePage => {
                if let Err(e) = open_external(OsStr::new(update::RELEASES_PAGE)) {
                    self.notice = Some(Notice::Error(
                        t!(
                            "notice.browser_failed",
                            error = e,
                            url = update::RELEASES_PAGE
                        )
                        .into(),
                    ));
                }
                Task::none()
            }
            Message::DismissUpdate => {
                self.update_dismissed = self.update.as_ref().map(|r| r.version.clone());
                Task::none()
            }
        }
    }

    fn check_for_update(&mut self, manual: bool) -> Task<Message> {
        if !update::supported()
            || matches!(
                self.update_status,
                UpdateStatus::Checking | UpdateStatus::Installing
            )
        {
            return Task::none();
        }
        self.update_status = UpdateStatus::Checking;
        Task::perform(run_blocking(update::find_newer), move |r| {
            Message::UpdateChecked(manual, r.and_then(|r| r))
        })
    }

    fn handle_tray(&mut self, update: tray::Update) -> Task<Message> {
        match update {
            tray::Update::Ready(handle) => {
                handle.set_state(self.tray_snapshot());
                self.tray_state = self.tray_snapshot();
                self.tray = Some(handle);
                Task::none()
            }
            tray::Update::Unavailable(reason) => {
                eprintln!("cryptdeck: no system tray ({reason}); closing the window quits");
                // Started in the background but nowhere to hide: show the window.
                if self.window.is_none() {
                    return self.show_window();
                }
                Task::none()
            }
            tray::Update::Event(event) => match event {
                tray::Event::Show => self.show_window(),
                tray::Event::Unlock(path) => {
                    let show = self.show_window();
                    let focus = self.open_unlock_form(path);
                    show.chain(focus)
                }
                tray::Event::Open(path) => match self.mounted_volume(&path) {
                    Some(m) => match m.mount_point.clone() {
                        Some(mp) => self.handle(Message::Open(mp)),
                        None => Task::none(),
                    },
                    None => Task::none(),
                },
                tray::Event::Lock(path) => match self.mounted_volume(&path).cloned() {
                    Some(m) => self.handle(Message::Lock(m)),
                    None => Task::none(),
                },
                tray::Event::LockAll => self.handle(Message::LockAll),
                tray::Event::Quit => iced::exit(),
            },
        }
    }

    /// Bring the window to the front, opening it again if it was closed.
    fn show_window(&mut self) -> Task<Message> {
        match self.window {
            Some(id) => Task::batch([window::minimize(id, false), window::gain_focus(id)]),
            None => {
                let (id, open) = window::open(window_settings());
                self.window = Some(id);
                open.map(|_| Message::WindowOpened)
            }
        }
    }

    fn mounted_volume(&self, path: &Path) -> Option<&MountedVolume> {
        self.mounted.iter().find(|m| m.volume == path)
    }

    fn tray_snapshot(&self) -> tray::State {
        tray::State {
            volumes: self
                .entries()
                .iter()
                .map(|e| tray::Volume {
                    name: display_name(e.path),
                    path: e.path.to_path_buf(),
                    unlocked: e.mounted.is_some(),
                    can_open: e.mounted.is_some_and(|m| m.mount_point.is_some()),
                })
                .collect(),
            busy: self.busy.is_some(),
        }
    }

    /// Push the current volumes to the tray, but only when something it
    /// shows has changed (not on every keystroke).
    fn sync_tray(&mut self) {
        let Some(handle) = &self.tray else { return };
        let state = self.tray_snapshot();
        if state != self.tray_state {
            handle.set_state(state.clone());
            self.tray_state = state;
        }
    }

    /// Remember a volume and open its unlock form.
    fn add_volume(&mut self, path: PathBuf) -> Task<Message> {
        if path.is_dir() {
            self.notice = Some(Notice::Error(
                t!("notice.is_folder", name = display_name(&path)).into(),
            ));
            return Task::none();
        }
        let path = path.canonicalize().unwrap_or(path);
        if !self.saved.contains(&path) {
            self.saved.push(path.clone());
            self.persist();
        }
        if self.mounted.iter().any(|m| m.volume == path) {
            return Task::none();
        }
        self.open_unlock_form(path)
    }

    fn open_unlock_form(&mut self, path: PathBuf) -> Task<Message> {
        if self.busy.is_some() {
            return Task::none();
        }
        self.notice = None;
        self.unlock = Some(UnlockForm::new(path));
        operation::focus(PASSWORD_ID)
    }

    fn persist_settings(&mut self) {
        if let Err(e) = store::save_settings(&self.settings) {
            self.notice = Some(Notice::Error(
                t!("notice.settings_save_failed", error = e).into(),
            ));
        }
    }

    fn persist(&mut self) {
        if let Err(e) = store::save(&self.saved) {
            self.notice = Some(Notice::Error(
                t!("notice.list_save_failed", error = e).into(),
            ));
        }
    }

    /// Saved volumes first, in the order they were added, then anything
    /// mounted outside Cryptdeck.
    fn entries(&self) -> Vec<Entry<'_>> {
        let find = |p: &Path| self.mounted.iter().find(|m| m.volume == p);
        let mut entries: Vec<Entry> = self
            .saved
            .iter()
            .map(|p| Entry {
                path: p,
                saved: true,
                mounted: find(p),
            })
            .collect();
        for m in &self.mounted {
            if !self.saved.contains(&m.volume) {
                entries.push(Entry {
                    path: &m.volume,
                    saved: false,
                    mounted: Some(m),
                });
            }
        }
        entries
    }

    // ----- View -----

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        if self.drop_hover {
            return container(
                container(
                    column![
                        text(t!("drop.title")).size(22).font(SEMIBOLD),
                        text(t!("drop.body")).style(style::muted),
                    ]
                    .spacing(8)
                    .align_x(Alignment::Center),
                )
                .center(Length::Fill)
                .style(style::drop_zone),
            )
            .padding(16)
            .into();
        }

        let mut page = Column::new().spacing(20).push(self.header());
        if self.show_settings {
            page = page.push(self.settings_view());
        }
        if let Some(banner) = self.backend_banner() {
            page = page.push(banner);
        }
        if let Some(banner) = self.update_banner() {
            page = page.push(banner);
        }
        if let Some(notice) = self.notice_view() {
            page = page.push(notice);
        }

        let entries = self.entries();
        if entries.is_empty() {
            page = page.push(self.empty_state());
        } else {
            let mut list = Column::new().spacing(10);
            for entry in &entries {
                list = list.push(self.volume_card(entry));
            }
            page = page
                .push(
                    column![
                        row![
                            text(t!("list.title"))
                                .size(13)
                                .font(SEMIBOLD)
                                .style(style::muted),
                            text(entries.len().to_string()).size(13).style(style::muted),
                        ]
                        .spacing(6),
                        list,
                    ]
                    .spacing(10),
                )
                .push(self.footer());
        }

        scrollable(
            container(page.padding([28, 28]).max_width(820))
                .center_x(Length::Fill)
                .padding(iced::Padding::ZERO),
        )
        .height(Length::Fill)
        .into()
    }

    fn header(&self) -> Element<'_, Message> {
        let status = match &self.backend_state {
            BackendState::Checking => t!("header.checking").into(),
            BackendState::Ready(version) => version.clone(),
            BackendState::Missing
            | BackendState::NeedsSetup
            | BackendState::SettingUp
            | BackendState::Broken(_) => String::new(),
        };
        let mut title = column![text("Cryptdeck").size(26).font(SEMIBOLD)].spacing(2);
        if !status.is_empty() {
            title = title.push(text(status).size(12).style(style::muted));
        }
        row![
            title,
            space::horizontal(),
            button(
                text(if self.show_settings {
                    t!("header.close_settings")
                } else {
                    t!("header.settings")
                })
                .size(13)
            )
            .padding([7, 12])
            .style(if self.show_settings {
                style::btn_secondary
            } else {
                style::btn_ghost
            })
            .on_press(Message::ToggleSettings),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    }

    /// System / Light / Dark.
    fn theme_switch(&self) -> Element<'_, Message> {
        let mut options = Row::new().spacing(2);
        for pref in ThemePref::ALL {
            let label = match pref {
                ThemePref::System => t!("theme.system"),
                ThemePref::Light => t!("theme.light"),
                ThemePref::Dark => t!("theme.dark"),
            };
            options = options.push(
                button(text(label).size(12))
                    .padding([5, 10])
                    .style(style::btn_segment(self.settings.theme == pref))
                    .on_press(Message::ThemePicked(pref)),
            );
        }
        container(options).padding(3).style(style::track).into()
    }

    fn settings_view(&self) -> Element<'_, Message> {
        let (available, screen_lock, status) = match &self.autolock_status {
            AutoLockStatus::Starting => (true, true, None),
            AutoLockStatus::Ready { screen_lock: true } => (true, true, None),
            AutoLockStatus::Ready { screen_lock: false } => {
                (true, false, Some(t!("settings.no_screen_lock").to_string()))
            }
            AutoLockStatus::Unavailable => {
                (false, false, Some(t!("settings.unavailable").to_string()))
            }
            AutoLockStatus::NeedsPassword => (
                false,
                false,
                Some(t!("settings.autolock_needs_password").to_string()),
            ),
        };
        let mut col = column![
            text(t!("settings.autolock")).size(15).font(SEMIBOLD),
            checkbox(self.settings.lock_on_sleep)
                .label(t!("settings.on_sleep"))
                .style(style::check)
                .on_toggle_maybe(available.then_some(Message::LockOnSleepToggled)),
            checkbox(self.settings.lock_on_screen_lock)
                .label(t!("settings.on_screen_lock"))
                .style(style::check)
                .on_toggle_maybe(
                    (available && screen_lock).then_some(Message::LockOnScreenLockToggled)
                ),
            text(t!("settings.open_files")).size(12).style(style::muted),
        ]
        .spacing(12);
        if let Some(status) = status {
            col = col.push(text(status).size(12).style(style::muted));
        }
        if available && !self.sleep_delay {
            col = col.push(
                text(t!("settings.no_sleep_delay"))
                    .size(12)
                    .style(style::muted),
            );
        }
        let startup = column![
            text(t!("settings.startup")).size(15).font(SEMIBOLD),
            checkbox(self.settings.start_at_login)
                .label(t!("settings.start_at_login"))
                .style(style::check)
                .on_toggle_maybe(autostart::supported().then_some(Message::StartAtLoginToggled)),
            text(if autostart::supported() {
                t!("settings.start_at_login_hint")
            } else {
                t!("settings.start_at_login_unavailable")
            })
            .size(12)
            .style(style::muted),
        ]
        .spacing(12);
        let updates = self.updates_settings();
        let appearance = column![
            text(t!("settings.appearance")).size(15).font(SEMIBOLD),
            row![
                text(t!("settings.theme")).width(Length::Fill),
                self.theme_switch(),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(t!("settings.theme_hint")).size(12).style(style::muted),
        ]
        .spacing(12);
        let col = column![
            appearance,
            container(space::horizontal())
                .height(1)
                .width(Length::Fill)
                .style(style::divider),
            col,
            container(space::horizontal())
                .height(1)
                .width(Length::Fill)
                .style(style::divider),
            startup,
            container(space::horizontal())
                .height(1)
                .width(Length::Fill)
                .style(style::divider),
            updates,
        ]
        .spacing(20);
        container(col)
            .padding(20)
            .width(Length::Fill)
            .style(style::card)
            .into()
    }

    fn updates_settings(&self) -> Element<'_, Message> {
        if !update::supported() {
            return column![
                text(t!("settings.updates")).size(15).font(SEMIBOLD),
                text(t!("settings.updates_flatpak"))
                    .size(12)
                    .style(style::muted),
            ]
            .spacing(12)
            .into();
        }
        let checking = self.update_status == UpdateStatus::Checking;
        let status = match &self.update_status {
            UpdateStatus::Checking => t!("settings.updates_checking").to_string(),
            UpdateStatus::Installing => t!("update.installing").to_string(),
            UpdateStatus::UpToDate => {
                t!("settings.updates_up_to_date", version = update::CURRENT).to_string()
            }
            UpdateStatus::Failed(e) => t!("settings.updates_failed", error = e).to_string(),
            UpdateStatus::Idle => match &self.update {
                Some(r) => t!("update.available", version = r.version).to_string(),
                None => t!("settings.updates_version", version = update::CURRENT).to_string(),
            },
        };
        column![
            text(t!("settings.updates")).size(15).font(SEMIBOLD),
            checkbox(self.settings.check_for_updates)
                .label(t!("settings.check_for_updates"))
                .style(style::check)
                .on_toggle(Message::CheckForUpdatesToggled),
            row![
                button(text(t!("settings.check_now")).size(13))
                    .padding([6, 12])
                    .style(style::btn_secondary)
                    .on_press_maybe(
                        (!checking && self.update_status != UpdateStatus::Installing)
                            .then_some(Message::CheckForUpdates)
                    ),
                text(status).size(12).style(style::muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(t!("settings.updates_hint"))
                .size(12)
                .style(style::muted),
        ]
        .spacing(12)
        .into()
    }

    fn update_banner(&self) -> Option<Element<'_, Message>> {
        let release = self.update.as_ref()?;
        let installing = self.update_status == UpdateStatus::Installing;
        if !installing && self.update_dismissed.as_deref() == Some(release.version.as_str()) {
            return None;
        }
        let mut buttons = Row::new().spacing(8);
        if release.installable() {
            buttons = buttons.push(
                button(text(if installing {
                    t!("update.installing")
                } else {
                    t!("update.install")
                }))
                .padding([8, 16])
                .style(style::btn_primary)
                .on_press_maybe(
                    (!installing && self.busy.is_none()).then_some(Message::InstallUpdate),
                ),
            );
        }
        buttons = buttons.push(
            button(text(t!("update.release_page")))
                .padding([8, 16])
                .style(if release.installable() {
                    style::btn_secondary
                } else {
                    style::btn_primary
                })
                .on_press(Message::OpenReleasePage),
        );
        buttons = buttons.push(
            button(text(t!("update.later")))
                .padding([8, 16])
                .style(style::btn_ghost)
                .on_press_maybe((!installing).then_some(Message::DismissUpdate)),
        );
        let body = if release.installable() {
            t!("update.body_install", current = update::CURRENT)
        } else {
            t!("update.body_download", current = update::CURRENT)
        };
        Some(
            container(
                column![
                    text(t!("update.available", version = release.version))
                        .size(15)
                        .font(SEMIBOLD),
                    text(body).size(14),
                    buttons,
                ]
                .spacing(10),
            )
            .padding(18)
            .width(Length::Fill)
            .style(style::banner(Tone::Success))
            .into(),
        )
    }

    fn backend_banner(&self) -> Option<Element<'_, Message>> {
        if let BackendState::NeedsSetup | BackendState::SettingUp = self.backend_state {
            return Some(self.setup_banner());
        }
        let (title, body) = match &self.backend_state {
            BackendState::Missing => (
                t!("banner.missing.title"),
                t!("banner.missing.body").to_string(),
            ),
            BackendState::Broken(e) => (t!("banner.broken.title"), e.clone()),
            _ => return None,
        };
        Some(
            container(
                column![
                    text(title).size(15).font(SEMIBOLD),
                    text(body).size(14),
                    row![
                        button(text(t!("banner.get")))
                            .padding([8, 16])
                            .style(style::btn_primary)
                            .on_press(Message::GetVeraCrypt),
                        button(text(t!("banner.check_again")))
                            .padding([8, 16])
                            .style(style::btn_secondary)
                            .on_press(Message::Recheck),
                    ]
                    .spacing(8),
                ]
                .spacing(10),
            )
            .padding(18)
            .width(Length::Fill)
            .style(style::banner(Tone::Warning))
            .into(),
        )
    }

    fn setup_banner(&self) -> Element<'_, Message> {
        let running = matches!(self.backend_state, BackendState::SettingUp);
        let turn_on = if running {
            t!("banner.setup.running")
        } else {
            t!("banner.setup.turn_on")
        };
        container(
            column![
                text(t!("banner.setup.title")).size(15).font(SEMIBOLD),
                text(t!("banner.setup.body")).size(14),
                row![
                    button(text(turn_on))
                        .padding([8, 16])
                        .style(style::btn_primary)
                        .on_press_maybe((!running).then_some(Message::RunSetup)),
                    button(text(t!("banner.check_again")))
                        .padding([8, 16])
                        .style(style::btn_secondary)
                        .on_press_maybe((!running).then_some(Message::Recheck)),
                ]
                .spacing(8),
                text(t!("banner.setup.manual")).size(12).style(style::muted),
            ]
            .spacing(10),
        )
        .padding(18)
        .width(Length::Fill)
        .style(style::banner(Tone::Warning))
        .into()
    }

    fn notice_view(&self) -> Option<Element<'_, Message>> {
        let (message, tone) = match self.notice.as_ref()? {
            Notice::Success(m) => (m, Tone::Success),
            Notice::Error(m) => (m, Tone::Danger),
        };
        Some(
            container(
                row![
                    text(message.as_str()).size(14).width(Length::Fill),
                    button(text(t!("dismiss")).size(13))
                        .padding([5, 10])
                        .style(style::btn_ghost)
                        .on_press(Message::DismissNotice),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(iced::Padding::new(8.0).left(16))
            .width(Length::Fill)
            .style(style::banner(tone))
            .into(),
        )
    }

    fn empty_state(&self) -> Element<'_, Message> {
        container(
            column![
                text(t!("empty.title")).size(20).font(SEMIBOLD),
                text(t!("empty.body"))
                    .style(style::muted)
                    .align_x(Alignment::Center),
                button(text(t!("add_volume")).size(15))
                    .padding([10, 22])
                    .style(style::btn_primary)
                    .on_press(Message::AddVolume),
            ]
            .spacing(14)
            .align_x(Alignment::Center),
        )
        .padding(48)
        .width(Length::Fill)
        .style(style::card)
        .into()
    }

    fn footer(&self) -> Element<'_, Message> {
        let any_mounted = !self.mounted.is_empty();
        column![
            row![
                button(text(t!("add_volume")))
                    .padding([8, 16])
                    .style(style::btn_secondary)
                    .on_press(Message::AddVolume),
                text(t!("footer.drag")).size(13).style(style::muted),
                space::horizontal(),
                if any_mounted {
                    Element::from(
                        button(text(t!("lock_all")))
                            .padding([8, 16])
                            .style(style::btn_danger_ghost)
                            .on_press_maybe(self.busy.is_none().then_some(Message::LockAll)),
                    )
                } else {
                    space::horizontal().width(0).into()
                },
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(if self.tray.is_some() {
                t!("footer.tray")
            } else {
                t!("footer.stay_unlocked")
            })
            .size(12)
            .style(style::muted),
        ]
        .spacing(12)
        .into()
    }

    fn volume_card<'a>(&'a self, entry: &Entry<'a>) -> Element<'a, Message> {
        let unlocked = entry.mounted.is_some();
        let subtitle = match entry.mounted.and_then(|m| m.mount_point.as_ref()) {
            Some(mp) => t!("card.unlocked_at", path = mp.display()).into(),
            None if unlocked => t!("status.unlocked").into(),
            None => entry.path.parent().map(pretty_dir).unwrap_or_default(),
        };

        let busy_label = match &self.busy {
            Some(Busy::Unlocking(p)) if p == entry.path => Some(t!("busy.unlocking")),
            Some(Busy::Locking(p)) if p == entry.path => Some(t!("busy.locking")),
            Some(Busy::LockingAll) if unlocked => Some(t!("busy.locking")),
            _ => None,
        };
        let form_open = self.unlock.as_ref().filter(|f| f.volume == entry.path);
        let idle = self.busy.is_none();
        let can_unlock = idle && !matches!(self.backend_state, BackendState::Missing);

        let actions: Element<_> = if let Some(label) = busy_label {
            text(label).size(13).style(style::muted).into()
        } else if let Some(m) = entry.mounted {
            row![
                button(text(t!("open")))
                    .padding([7, 14])
                    .style(style::btn_primary)
                    .on_press_maybe(m.mount_point.clone().map(Message::Open)),
                button(text(t!("lock")))
                    .padding([7, 14])
                    .style(style::btn_secondary)
                    .on_press_maybe(idle.then(|| Message::Lock(m.clone()))),
            ]
            .spacing(8)
            .into()
        } else if form_open.is_some() {
            space::horizontal().width(0).into()
        } else {
            let mut r = row![button(text(t!("unlock")))
                .padding([7, 14])
                .style(style::btn_primary)
                .on_press_maybe(
                    can_unlock.then(|| Message::StartUnlock(entry.path.to_path_buf()))
                )]
            .spacing(4)
            .align_y(Alignment::Center);
            if entry.saved {
                r = r.push(
                    button(text(t!("forget")).size(13))
                        .padding([7, 10])
                        .style(style::btn_ghost)
                        .on_press_maybe(idle.then(|| Message::Forget(entry.path.to_path_buf()))),
                );
            }
            r.into()
        };

        let summary = row![
            column![
                row![
                    text(display_name(entry.path)).size(15).font(SEMIBOLD),
                    status_pill(unlocked),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                text(subtitle).size(13).style(style::muted),
            ]
            .spacing(4)
            .width(Length::Fill),
            actions,
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let mut card = Column::new().spacing(16).push(summary);
        if let Some(form) = form_open {
            card = card
                .push(
                    container(space::horizontal())
                        .height(1)
                        .width(Length::Fill)
                        .style(style::divider),
                )
                .push(self.unlock_form(form));
        }
        container(card)
            .padding([16, 18])
            .width(Length::Fill)
            .style(style::card)
            .into()
    }

    fn unlock_form<'a>(&'a self, f: &'a UnlockForm) -> Element<'a, Message> {
        let busy = self.busy.is_some();

        let password = row![
            text_input(&t!("password"), f.password.0.as_str())
                .id(PASSWORD_ID)
                .secure(!f.show_password)
                .on_input_maybe(
                    (!busy).then_some(|p| Message::PasswordChanged(Password(Zeroizing::new(p))))
                )
                .on_submit(Message::Unlock)
                .padding(10)
                .style(style::input),
            button(text(if f.show_password {
                t!("hide")
            } else {
                t!("show")
            }))
            .style(style::btn_secondary)
            .padding(10)
            .on_press(Message::ToggleShowPassword),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let unlock_label = if busy {
            t!("busy.unlocking")
        } else {
            t!("unlock")
        };
        let buttons = row![
            button(text(unlock_label))
                .padding([9, 20])
                .style(style::btn_primary)
                .on_press_maybe((!busy).then_some(Message::Unlock)),
            button(text(t!("cancel")))
                .padding([9, 14])
                .style(style::btn_ghost)
                .on_press_maybe((!busy).then_some(Message::CancelUnlock)),
            space::horizontal(),
            button(
                text(if f.advanced {
                    t!("advanced.hide")
                } else {
                    t!("advanced.show")
                })
                .size(13)
            )
            .padding([7, 10])
            .style(style::btn_ghost)
            .on_press(Message::ToggleAdvanced),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut form = Column::new().spacing(12);
        form = if cfg!(windows) {
            form.push(text(t!("windows_prompt")))
        } else {
            form.push(password)
        };
        if let Some(error) = &f.error {
            form = form.push(text(error.as_str()).size(14).style(style::danger_text));
        }
        form = form.push(buttons);
        if f.advanced {
            form = form.push(self.advanced_options(f, busy));
        }
        form.into()
    }

    fn advanced_options<'a>(&'a self, f: &'a UnlockForm, busy: bool) -> Element<'a, Message> {
        let label = |s: String| text(s).size(14).width(160);
        let hint = |s: String| text(s).size(12).style(style::muted);

        let pim = row![
            label("PIM".into()),
            column![
                text_input(&t!("pim.placeholder"), &f.pim)
                    .secure(true)
                    .on_input_maybe((!busy).then_some(Message::PimChanged))
                    .on_submit(Message::Unlock)
                    .padding(8)
                    .style(style::input)
                    .width(320),
                hint(t!("pim.hint").into()),
            ]
            .spacing(4),
        ]
        .spacing(8);

        let mut keyfile_list = Column::new().spacing(4);
        for (i, kf) in f.keyfiles.iter().enumerate() {
            keyfile_list = keyfile_list.push(
                row![
                    text(kf.display().to_string()).size(13).width(Length::Fill),
                    button(text(t!("remove")).size(12))
                        .padding([4, 8])
                        .style(style::btn_danger_ghost)
                        .on_press(Message::RemoveKeyfile(i)),
                ]
                .align_y(Alignment::Center),
            );
        }
        let keyfiles = row![
            label(t!("keyfiles").into()),
            column![
                keyfile_list,
                button(text(t!("add_keyfiles")))
                    .padding([7, 14])
                    .style(style::btn_secondary)
                    .on_press(Message::AddKeyfiles),
            ]
            .spacing(6)
            .width(Length::Fill),
        ]
        .spacing(8);

        let mount_point: Element<_> = if !self.backend.supports_mount_point() {
            row![
                label(t!("folder.label").into()),
                hint(if cfg!(windows) {
                    t!("folder.windows").into()
                } else {
                    t!("folder.system").into()
                })
                .width(Length::Fill),
            ]
            .spacing(8)
            .into()
        } else {
            row![
                label(t!("folder.label").into()),
                column![
                    row![
                        text_input(&t!("folder.placeholder"), &f.mount_point)
                            .on_input_maybe((!busy).then_some(Message::MountPointChanged))
                            .on_submit(Message::Unlock)
                            .padding(8)
                            .style(style::input),
                        button(text(t!("choose")))
                            .padding([7, 14])
                            .style(style::btn_secondary)
                            .on_press(Message::BrowseMountPoint),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    hint(t!("folder.hint").into()),
                ]
                .spacing(4)
                .width(Length::Fill),
            ]
            .spacing(8)
            .into()
        };

        let hidden = row![
            label(String::new()),
            column![
                checkbox(f.hidden)
                    .label(t!("hidden.label"))
                    .style(style::check)
                    .on_toggle(Message::HiddenToggled),
                hint(t!("hidden.hint").into()),
            ]
            .spacing(4),
        ]
        .spacing(8);

        let read_only = row![
            label(String::new()),
            checkbox(f.read_only)
                .label(t!("read_only"))
                .style(style::check)
                .on_toggle(Message::ReadOnlyToggled),
        ]
        .spacing(8);

        container(column![pim, keyfiles, mount_point, hidden, read_only].spacing(16))
            .padding(iced::Padding::new(0.0).top(4))
            .into()
    }
}

/// Window and keyboard events the app reacts to.
fn window_events() -> Subscription<Message> {
    event::listen_with(|event, _status, _window| match event {
        // Pick up volumes mounted or dismounted elsewhere.
        Event::Window(window::Event::Focused) => Some(Message::WindowFocused),
        Event::Window(window::Event::FileHovered(_)) => Some(Message::FileHovered),
        Event::Window(window::Event::FilesHoveredLeft) => Some(Message::FilesHoveredLeft),
        Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(Message::CancelUnlock),
        _ => None,
    })
}

/// "● Locked" / "● Unlocked".
fn status_pill<'a>(unlocked: bool) -> Element<'a, Message> {
    container(
        row![
            container(space::horizontal())
                .width(6)
                .height(6)
                .style(style::dot(unlocked)),
            text(if unlocked {
                t!("status.unlocked")
            } else {
                t!("status.locked")
            })
            .size(11)
            .font(SEMIBOLD),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([2, 8])
    .style(style::pill(unlocked))
    .into()
}

/// A short, human-friendly name for a volume: the file name, or the full
/// path for devices like `/dev/sdb1`.
fn display_name(path: &Path) -> String {
    if path.starts_with("/dev") {
        return path.display().to_string();
    }
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// A folder path for display, with the home folder shown as `~`.
fn pretty_dir(dir: &Path) -> String {
    match dirs::home_dir().and_then(|home| dir.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => dir.display().to_string(),
    }
}

/// Run blocking backend work on a worker thread so the UI stays responsive.
/// Errors become display strings; a panic in the worker becomes an error
/// instead of taking the window down with it.
fn background<T: Send + 'static>(
    f: impl FnOnce() -> cryptdeck_core::Result<T> + Send + 'static,
) -> impl Future<Output = Result<T, String>> {
    let fut = run_blocking(move || f().map_err(|e| e.to_string()));
    async move { fut.await.and_then(|r| r) }
}

/// A tick shortly after starting, then every few hours, for the automatic
/// update check. A plain thread, since iced runs here without an async
/// runtime that has timers.
fn update_ticks() -> Task<Message> {
    let (tx, rx) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        std::thread::sleep(UPDATE_FIRST_CHECK);
        while tx.unbounded_send(()).is_ok() {
            std::thread::sleep(UPDATE_INTERVAL);
        }
    });
    Task::run(rx, |()| Message::UpdateTick)
}

/// Run `f` on a worker thread. `Err` means the worker panicked.
fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> impl Future<Output = Result<T, String>> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    async move { rx.await.map_err(|_| t!("internal_error").to_string()) }
}

/// Open a folder in the file manager, or a URL in the browser.
fn open_external(target: &OsStr) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let program = "xdg-open";

    let mut child = std::process::Command::new(program).arg(target).spawn()?;
    // Reap the child when it exits so it doesn't linger as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_are_short_but_devices_stay_whole() {
        assert_eq!(
            display_name(Path::new("/home/me/My Vault.hc")),
            "My Vault.hc"
        );
        assert_eq!(display_name(Path::new("/dev/sdb1")), "/dev/sdb1");
    }

    #[test]
    fn password_debug_is_redacted() {
        let p = Password(Zeroizing::new("hunter2".into()));
        let shown = format!("{:?}", Message::PasswordChanged(p));
        assert!(!shown.contains("hunter2"), "{shown}");
    }
}

#[cfg(test)]
mod translation_tests {
    /// Every `t!("key")` in the source must exist in English and German;
    /// a missing key would show up in the UI as the raw key.
    #[test]
    fn every_key_is_translated() {
        let sources = [
            include_str!("main.rs"),
            include_str!("tray.rs"),
            include_str!("autolock.rs"),
        ];
        let mut keys: Vec<&str> = Vec::new();
        for src in sources {
            // Skip this test module, whose comments mention `t!`.
            let src = src.split("mod translation_tests").next().unwrap_or(src);
            for (i, _) in src.match_indices("t!(\"") {
                // A standalone `t!(`, not the end of e.g. `format!(`.
                let before = src[..i].chars().next_back().unwrap_or(' ');
                if before.is_alphanumeric() || before == '_' {
                    continue;
                }
                let rest = &src[i + 4..];
                keys.extend(rest.split('"').next());
            }
        }
        keys.sort();
        keys.dedup();
        assert!(keys.len() > 60, "found only {} keys", keys.len());
        for locale in ["en", "de"] {
            for key in &keys {
                let text = rust_i18n::t!(*key, locale = locale);
                assert_ne!(&*text, *key, "{key} has no {locale} translation");
            }
        }
    }
}
