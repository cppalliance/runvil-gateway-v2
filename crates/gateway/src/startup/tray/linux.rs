//! Linux system tray through the StatusNotifierItem (`org.kde.StatusNotifierItem`)
//! specification and `com.canonical.dbusmenu`, using the pure-Rust `zbus`
//! crate (C-3.9).

use super::{Choice, Entry, Feed, Gateway, PICTURE, TICK, TOOLTIP, layout, react};
use futures_util::StreamExt as _;
use menu::DbusMenuSignals as _;
use serde::Serialize;
use std::ffi::OsString;
use std::sync::mpsc;
use std::time::Instant;
use watcher::{GiveUp, Notice, Registration};

pub(super) mod menu;
pub(super) mod watcher;

/// The StatusNotifierItem object path.
pub(super) const SNI_PATH: &str = "/StatusNotifierItem";

/// Whether a desktop session is present: at least one of `DISPLAY`,
/// `WAYLAND_DISPLAY` and `DBUS_SESSION_BUS_ADDRESS` is set and non-empty.
pub(super) fn session_available(var: &dyn Fn(&str) -> Option<OsString>) -> bool {
    ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"]
        .iter()
        .any(|name| var(name).is_some_and(|value| !value.is_empty()))
}

/// A StatusNotifierItem icon pixmap: `(iiay)`.
#[derive(Debug, Clone, Serialize, zbus::Type)]
pub(super) struct PixelIcon {
    /// Width in pixels.
    pub(super) width: i32,
    /// Height in pixels.
    pub(super) height: i32,
    /// Pixels in ARGB32 network-byte order.
    pub(super) data: Vec<u8>,
}

/// Converts 32 by 32 RGBA pixels (R, G, B, A) to StatusNotifierItem ARGB32
/// network-byte-order pixels (A, R, G, B).
pub(super) fn icon_from_rgba(rgba: &[u8; 32 * 32 * 4]) -> PixelIcon {
    let mut data = rgba.to_vec();
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    PixelIcon {
        width: 32,
        height: 32,
        data,
    }
}

/// Menu labels in dbusmenu: underscores mark access keys unless doubled.
pub(super) fn label_text(text: &str) -> String {
    text.replace('_', "__")
}

/// The SNI tooltip: `(sa(iiay)ss)`.
#[derive(Debug, Clone, Serialize, zbus::Type)]
struct ToolTip {
    icon_name: String,
    icon_pixmap: Vec<PixelIcon>,
    title: String,
    description: String,
}

/// The StatusNotifierItem object registered on the session bus.
#[derive(Debug)]
pub(super) struct Sni {
    icon: PixelIcon,
    feed: Feed,
    choices: mpsc::Sender<Choice>,
}

impl Sni {
    /// Builds the item for `feed`, sending chosen actions to `choices`.
    pub(super) fn new(feed: &Feed, choices: mpsc::Sender<Choice>) -> Self {
        Self {
            icon: icon_from_rgba(PICTURE),
            feed: feed.clone(),
            choices,
        }
    }
}

#[expect(
    clippy::unused_self,
    reason = "the zbus interface macro requires &self getters and methods"
)]
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Sni {
    #[zbus(property)]
    fn category(&self) -> String {
        "ApplicationStatus".to_owned()
    }

    #[zbus(property)]
    fn id(&self) -> String {
        "runvil-gateway".to_owned()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        TOOLTIP.to_owned()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "Active".to_owned()
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<PixelIcon> {
        vec![self.icon.clone()]
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::ObjectPath<'static> {
        zbus::ObjectPath::from_static_str_unchecked(menu::MENU_PATH)
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            icon_name: String::new(),
            icon_pixmap: vec![self.icon.clone()],
            title: TOOLTIP.to_owned(),
            description: String::new(),
        }
    }

    fn activate(&self, x: i32, y: i32) {
        let _ = (x, y);
        if self.feed.serving() {
            let _ = self.choices.send(Choice::Settings);
        }
    }

    fn secondary_activate(&self, x: i32, y: i32) {
        let _ = (x, y);
    }

    fn context_menu(&self, x: i32, y: i32) -> zbus::fdo::Result<()> {
        let _ = (x, y);
        Err(zbus::fdo::Error::UnknownMethod(
            "Not supported, please use `menu`".to_owned(),
        ))
    }

    fn scroll(&self, delta: i32, orientation: String) {
        let _ = (delta, orientation);
    }

    #[zbus(signal)]
    async fn new_icon(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        status: &str,
    ) -> zbus::Result<()>;
}

/// The Gateway state the tray menu reflects at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    line: String,
    reason: Option<String>,
    login: bool,
    serving: bool,
}

impl Snapshot {
    /// Reads the state once, so a change during D-Bus setup is seen on the
    /// first loop tick. `login` is cached: the autostart entry is read at
    /// start-up and after a Launch at Login choice, not on every tick.
    fn read(feed: &Feed, login: bool) -> Self {
        Self {
            line: feed.line(),
            reason: feed.reason(),
            login,
            serving: feed.serving(),
        }
    }

    /// The menu's entries for this snapshot.
    fn entries(&self, gateway: &Gateway) -> Vec<Entry> {
        layout(
            self.line.clone(),
            self.reason.clone(),
            gateway.workshop.is_some(),
            self.login,
            self.serving,
        )
    }
}

/// Shows the StatusNotifierItem until `feed` says it should go, or logs why
/// there is no desktop tray and returns at once in a headless session.
///
/// While the session bus connection lives, the SNI and dbusmenu objects stay
/// exported and registration is retried with bounded backoff until
/// `org.kde.StatusNotifierWatcher` appears; it registers again immediately if
/// the watcher restarts and changes owner. If no watcher registers within
/// `watcher::STARTUP_BUDGET` while serving, or serving stops while no
/// watcher registration exists, the loop returns so `Tray::icon_gone()` is
/// true and a stopped Gateway exits instead of waiting for a Quit that no
/// visible icon can offer.
pub(super) fn run(feed: &Feed, gateway: &Gateway) -> Result<(), String> {
    if !session_available(&|name| std::env::var_os(name)) {
        tracing::info!(
            "no tray icon: no desktop session (DISPLAY, WAYLAND_DISPLAY and DBUS_SESSION_BUS_ADDRESS are not set)"
        );
        return Ok(());
    }
    let started = Instant::now();
    let mut login = gateway.launches_at_login();
    let initial = Snapshot::read(feed, login);
    let (choices, receiver) = mpsc::channel();
    let (menu_object, menu_handle) = menu::create(initial.entries(gateway), choices.clone());
    let sni = Sni::new(feed, choices);
    let service_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let menu_path = menu::MENU_PATH;
    zbus::block_on(async move {
        let connection = zbus::connection::Builder::session()
            .name(service_name.clone())
            .serve_at(SNI_PATH, sni)
            .serve_at(menu_path, menu_object)
            .build()
            .await
            .map_err(|error| format!("cannot connect to the session bus: {error}"))?;
        let mut owner_changes = match watcher_owner_changes(&connection).await {
            Ok(stream) => Some(stream),
            Err(error) => {
                tracing::warn!(
                    "cannot watch for StatusNotifierWatcher owner changes: {error}; registration is retried periodically"
                );
                None
            }
        };
        let mut owner_retry_at = Instant::now() + watcher::INITIAL_RETRY;
        let mut owner_retry_delay = watcher::INITIAL_RETRY;
        let mut registration = Registration::new(Instant::now());
        let mut shown = initial;
        while !feed.closing() {
            while let Ok(choice) = receiver.try_recv() {
                react(choice, gateway);
                if choice == Choice::LaunchAtLogin {
                    login = gateway.launches_at_login();
                }
                let now = Snapshot::read(feed, login);
                update(&connection, &menu_handle, now.entries(gateway)).await;
                shown = now;
            }
            let now = Snapshot::read(feed, login);
            if now != shown {
                let entries = now.entries(gateway);
                update(&connection, &menu_handle, entries).await;
                shown = now;
            }
            if connection.is_closed() {
                tracing::info!("the tray icon's service stopped");
                break;
            }
            if owner_changes.is_none() && Instant::now() >= owner_retry_at {
                if let Ok(stream) = watcher_owner_changes(&connection).await {
                    owner_changes = Some(stream);
                    // A panel may have restarted while we could not watch it.
                    registration.watcher_changed(Instant::now(), true);
                } else {
                    owner_retry_at = Instant::now() + owner_retry_delay;
                    owner_retry_delay = (owner_retry_delay * 2).min(watcher::MAX_RETRY);
                }
            }
            try_register(&connection, &service_name, &mut registration).await;
            // Checked after the first registration attempt: a bind_failed
            // launch stops serving before the loop starts, and must still try
            // to register so the error tray shows when a watcher exists.
            if should_stop(&registration, feed, started) {
                break;
            }
            let owner_change = async {
                match owner_changes.as_mut() {
                    Some(stream) => stream.next().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = tokio::time::sleep(TICK) => {}
                Some(signal) = owner_change => {
                    let has_owner = match signal.args() {
                        Ok(args) => args.new_owner.is_some(),
                        Err(_) => false,
                    };
                    registration.watcher_changed(Instant::now(), has_owner);
                }
            }
        }
        Ok::<(), String>(())
    })
}

/// Attempts registration when due, logging state transitions.
async fn try_register(
    connection: &zbus::Connection,
    service_name: &str,
    registration: &mut Registration,
) {
    if !registration.due(Instant::now()) {
        return;
    }
    match register(connection, service_name).await {
        Ok(()) => {
            if registration.succeeded() == Notice::Registered {
                tracing::info!("the tray icon is shown");
            }
        }
        Err(error) => {
            if registration.failed(Instant::now()) == Notice::Waiting {
                tracing::info!(
                    "waiting for the desktop tray's StatusNotifierWatcher ({error}); the tray icon appears when it is ready"
                );
            }
        }
    }
}

/// Logs why the tray loop is ending, returning whether it should end.
fn should_stop(registration: &Registration, feed: &Feed, started: Instant) -> bool {
    let Some(give_up) = registration.give_up(Instant::now(), feed.serving(), started) else {
        return false;
    };
    match give_up {
        GiveUp::UnregisteredWhileNotServing => tracing::info!(
            "serving stopped and no desktop tray icon is registered; closing the tray"
        ),
        GiveUp::NoWatcher => tracing::info!(
            "no StatusNotifierWatcher on the session bus; serving without a tray icon"
        ),
    }
    true
}

async fn register(connection: &zbus::Connection, service_name: &str) -> zbus::Result<()> {
    connection
        .call_method(
            Some(watcher::DESTINATION),
            watcher::PATH,
            Some(watcher::INTERFACE),
            watcher::REGISTER,
            &service_name,
        )
        .await
        .map(drop)
}

async fn watcher_owner_changes(
    connection: &zbus::Connection,
) -> zbus::Result<zbus::fdo::NameOwnerChangedStream> {
    let bus = zbus::fdo::DBusProxy::new(connection).await?;
    bus.receive_name_owner_changed_with_args(&[(0, watcher::DESTINATION)])
        .await
}

async fn update(connection: &zbus::Connection, handle: &menu::MenuHandle, entries: Vec<Entry>) {
    let revision = handle.set_entries(entries);
    if let Ok(iface) = connection
        .object_server()
        .interface::<_, menu::DbusMenu>(menu::MENU_PATH)
        .await
    {
        let _ = iface.layout_updated(revision, 0).await;
    }
}
