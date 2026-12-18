use super::Actions;
use super::Choice;
use super::Entry;
use super::Feed;
use super::Gateway;
use super::Phase;
use super::Tray;
use super::WORKSHOP_PROGRAM;
use super::layout;
use super::react;
use super::show;
use super::shows_tray;
use super::status_line;
use super::workshop_beside;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use crate::startup::cli::Launch;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use crate::startup::registry;
use crate::startup::registry::Registry as _;
use crate::startup::registry::StandIn;
use crate::startup::stop::Stop;
use gateway_platform::Summary;
use std::cell::RefCell;
use std::fs;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
fn busy(text: &str) -> Summary {
    Summary {
        busy: true,
        text: text.to_owned(),
    }
}

fn item(choice: Choice, text: &'static str, enabled: bool) -> Entry {
    Entry::Item {
        choice,
        text,
        enabled,
    }
}

#[test]
fn c3_9_c3_10_the_menu_has_the_contracts_items_in_its_order() {
    let cases = [(true, false), (false, true), (true, true), (false, false)];
    for ((workshop, login), serving) in cases
        .into_iter()
        .flat_map(|case| [(case, true), (case, false)])
    {
        assert_eq!(
            layout("Running - ready".to_owned(), None, workshop, login, serving),
            [
                Entry::Status("Running - ready".to_owned()),
                item(Choice::Workshop, "Workshop", workshop),
                // Greyed once serving stopped: its page is not served
                // (OVERNIGHT-DECISIONS.md 126).
                item(Choice::Settings, "Settings", serving),
                Entry::Separator,
                // Ticked when the login entry is there (C-3.10).
                Entry::Check {
                    choice: Choice::LaunchAtLogin,
                    text: "Launch at Login",
                    enabled: true,
                    checked: login,
                },
                Entry::Separator,
                item(Choice::Quit, "Quit", true),
            ]
        );
    }
}

#[test]
fn s1_28_c3_9_after_a_serving_error_a_greyed_line_under_the_status_gives_the_reason() {
    // D-133: the status line stays exactly as C-3.9 has it, and a second
    // disabled line right below it gives the reason; Settings is greyed.
    for (workshop, login) in [(true, false), (false, true)] {
        assert_eq!(
            layout(
                "Error - serving stopped".to_owned(),
                Some("Port 52011 is in use".to_owned()),
                workshop,
                login,
                false
            ),
            [
                Entry::Status("Error - serving stopped".to_owned()),
                Entry::Note("Port 52011 is in use".to_owned()),
                item(Choice::Workshop, "Workshop", workshop),
                item(Choice::Settings, "Settings", false),
                Entry::Separator,
                Entry::Check {
                    choice: Choice::LaunchAtLogin,
                    text: "Launch at Login",
                    enabled: true,
                    checked: login,
                },
                Entry::Separator,
                item(Choice::Quit, "Quit", true),
            ]
        );
    }
}

#[test]
fn s1_28_the_feed_has_no_reason_while_serving_and_the_reason_once_stopped() {
    let feed = Feed::new(&Progress::new());
    feed.started().done();
    assert_eq!(feed.reason(), None);
    assert!(feed.serving());
    feed.serving_stopped("Port 52011 is in use".to_owned());
    assert_eq!(feed.reason().as_deref(), Some("Port 52011 is in use"));
    assert_eq!(feed.line(), "Error - serving stopped");
    assert!(!feed.serving());
    // The first reason stays.
    feed.serving_stopped("something else".to_owned());
    assert_eq!(feed.reason().as_deref(), Some("Port 52011 is in use"));
    // A clone reads the same.
    assert_eq!(
        feed.clone().reason().as_deref(),
        Some("Port 52011 is in use")
    );
}

#[test]
fn s1_28_c3_9_test_builds_keep_a_stand_in_tray_without_an_icon() {
    // So a stopped test build stays as the real one does, and the outside
    // tests can see it (16.23; the conductor's OK). No icon is shown.
    let folder = Scratch::new("s1_28_stand_in_tray");
    let gateway = |stop: &Stop| Gateway {
        stop: stop.clone(),
        settings_url: String::new(),
        places: places_in(&folder),
        workshop: None,
        registry: Arc::new(StandIn::default()),
        program: None,
    };
    let stop = Stop::new();
    let feed = Feed::new(&Progress::new());
    let tray = show(Launch::default(), &feed, gateway(&stop)).expect("a stand-in tray");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!tray.icon_gone(), "the stand-in ended by itself");
    assert!(tray.end_now(Duration::from_secs(5)));
    // A headless launch has none.
    let headless = Launch {
        no_tray: true,
        ..Launch::default()
    };
    assert!(show(headless, &feed, gateway(&stop)).is_none());
}

#[test]
fn c3_10_the_trays_launch_at_login_toggles_the_entry() {
    let folder = Scratch::new("c3_10_tray_toggle");
    let program = folder.join("runvil-gateway.exe");
    let stand_in = Arc::new(StandIn::default());
    let gateway = Gateway {
        stop: Stop::new(),
        settings_url: String::new(),
        places: places_in(&folder),
        workshop: None,
        registry: stand_in.clone(),
        program: Some(program.clone()),
    };
    assert!(!gateway.launches_at_login());
    react(Choice::LaunchAtLogin, &gateway);
    assert!(gateway.launches_at_login());
    assert_eq!(
        stand_in
            .get(registry::RUN_KEY, registry::RUN_VALUE)
            .unwrap(),
        Some(registry::Value::Text(registry::login_entry(&program)))
    );
    react(Choice::LaunchAtLogin, &gateway);
    assert!(!gateway.launches_at_login());
    assert_eq!(stand_in.len(), 0);
    // Nothing else happened.
    assert!(!*gateway.stop.watch().borrow());
    assert!(!folder.join("home").exists());
}

#[test]
fn c3_10_with_no_program_path_ticking_writes_nothing() {
    let folder = Scratch::new("c3_10_no_program");
    let stand_in = Arc::new(StandIn::default());
    let gateway = Gateway {
        stop: Stop::new(),
        settings_url: String::new(),
        places: places_in(&folder),
        workshop: None,
        registry: stand_in.clone(),
        program: None,
    };
    react(Choice::LaunchAtLogin, &gateway);
    assert_eq!(stand_in.len(), 0);
}

#[test]
fn c3_9_each_choice_has_its_own_id_and_is_found_by_it() {
    let all = [
        Choice::Workshop,
        Choice::Settings,
        Choice::LaunchAtLogin,
        Choice::Quit,
    ];
    for choice in all {
        assert_eq!(Choice::from_id(choice.id()), Some(choice));
    }
    let mut ids: Vec<_> = all.iter().map(|choice| choice.id()).collect();
    ids.dedup();
    assert_eq!(ids.len(), all.len());
    assert_eq!(Choice::from_id("something else"), None);
}

#[test]
fn c3_9_c7_4_the_status_line_follows_the_gateways_state() {
    let idle = Summary::default();
    let downloading = busy("Downloading Qwen/Qwen3-4B-GGUF:Q4_K_M 42%");
    for (phase, progress, expected) in [
        (Phase::Starting, &idle, "Starting"),
        (Phase::Running, &idle, "Running - ready"),
        (
            Phase::Running,
            &downloading,
            "Running - Downloading Qwen/Qwen3-4B-GGUF:Q4_K_M 42%",
        ),
        // Busy while starting: the progress text, as Workshop's status bar.
        (
            Phase::Starting,
            &busy("Installing llama.cpp"),
            "Running - Installing llama.cpp",
        ),
        // Busy with no words says nothing more.
        (Phase::Running, &busy(""), "Running - ready"),
        (Phase::Starting, &busy(""), "Starting"),
        (Phase::Stopped, &idle, "Error - serving stopped"),
        (Phase::Stopped, &downloading, "Error - serving stopped"),
    ] {
        assert_eq!(
            status_line(phase, progress),
            expected,
            "{phase:?} {progress:?}"
        );
    }
}

#[test]
fn c3_9_c7_4_the_feed_reads_the_progress_the_start_up_and_a_failure() {
    let progress = Progress::new();
    let stop = Stop::new();
    let feed = Feed::new(&progress);
    assert_eq!(feed.line(), "Starting");
    feed.started().done();
    assert_eq!(feed.line(), "Running - ready");
    let _task = progress.begin("Starting Qwen3 12%");
    assert_eq!(feed.line(), "Running - Starting Qwen3 12%");
    assert!(!feed.closing());
    assert!(feed.serving());
    feed.serving_stopped("Port 52011 is in use".to_owned());
    assert_eq!(feed.line(), "Error - serving stopped");
    assert!(!feed.serving());
    // The icon stays with the error (the owner's answer, 2026-11-21: B).
    assert!(!feed.closing());
    // A stop keeps it too, with its line unchanged, until the process
    // exits (12.10).
    stop.request();
    assert!(!feed.closing());
    assert_eq!(feed.line(), "Error - serving stopped");
}

#[test]
fn c3_9_s1_24_a_stop_keeps_the_icon_unchanged_until_the_exit() {
    // The owner's bug of 2026-11-22 (12.10): a Gateway still running must
    // never be left without its icon, so a stop no longer removes it at
    // once (it replaces OVERNIGHT-DECISIONS.md 119's "at once"). C-3.9
    // allows no other status line, so the line and menu stay as they were.
    let progress = Progress::new();
    let stop = Stop::new();
    let feed = Feed::new(&progress);
    feed.started().done();
    let _task = progress.begin("Downloading Qwen3 12%");
    let tray = Tray::spawn(&feed, |feed| {
        while !feed.closing() {
            std::thread::sleep(Duration::from_millis(10));
        }
    })
    .unwrap();
    stop.request();
    assert_eq!(feed.line(), "Running - Downloading Qwen3 12%");
    assert!(feed.serving());
    assert!(!feed.closing());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !tray.thread.is_finished(),
        "the icon went when the stop began"
    );
    // It goes only when the process exits.
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[test]
fn c3_9_the_start_up_counts_as_done_when_its_mark_is_dropped_unused() {
    let feed = Feed::new(&Progress::new());
    drop(feed.started());
    assert_eq!(feed.line(), "Running - ready");
}

#[test]
fn c3_9_workshop_is_found_only_beside_the_gateway() {
    let folder = Scratch::new("c3_9_workshop_probe");
    assert_eq!(workshop_beside(folder.path()), None);
    // A folder of that name is not the program.
    fs::create_dir(folder.join(WORKSHOP_PROGRAM)).unwrap();
    assert_eq!(workshop_beside(folder.path()), None);
    fs::remove_dir(folder.join(WORKSHOP_PROGRAM)).unwrap();
    fs::write(folder.join(WORKSHOP_PROGRAM), b"").unwrap();
    assert_eq!(
        workshop_beside(folder.path()),
        Some(folder.join(WORKSHOP_PROGRAM))
    );
    assert_eq!(
        WORKSHOP_PROGRAM,
        if cfg!(windows) {
            "runvil-workshop.exe"
        } else {
            "runvil-workshop"
        }
    );
}

/// Records which action each choice called; opens and starts nothing.
#[derive(Default)]
struct Recorded(RefCell<Vec<&'static str>>);

impl Actions for Recorded {
    fn workshop(&self) {
        self.0.borrow_mut().push("workshop");
    }
    fn settings(&self) {
        self.0.borrow_mut().push("settings");
    }
    fn quit(&self) {
        self.0.borrow_mut().push("quit");
    }
    fn launch_at_login(&self) {
        self.0.borrow_mut().push("launch at login");
    }
}

#[test]
fn c3_9_each_item_calls_its_own_action() {
    for (choice, expected) in [
        (Choice::Workshop, vec!["workshop"]),
        (Choice::Settings, vec!["settings"]),
        (Choice::Quit, vec!["quit"]),
        (Choice::LaunchAtLogin, vec!["launch at login"]),
    ] {
        let recorded = Recorded::default();
        react(choice, &recorded);
        assert_eq!(*recorded.0.borrow(), expected, "{choice:?}");
    }
}

#[test]
fn c3_2_c3_6_the_tray_shows_unless_the_launch_serves_headless() {
    let launch = |print_url, browser, login, no_tray| Launch {
        print_url,
        browser,
        login,
        no_tray,
    };
    // Workshop's launch has no arguments (C-3.2).
    assert!(shows_tray(Launch::default()));
    assert!(shows_tray(launch(false, true, false, false)));
    assert!(shows_tray(launch(false, false, true, false)));
    assert!(!shows_tray(launch(false, false, false, true)));
    assert!(!shows_tray(launch(true, false, false, false)));
    assert!(!shows_tray(launch(false, true, true, true)));
}

/// The places of a home inside `folder`.
fn places_in(folder: &Scratch) -> Places {
    let home = folder.join("home");
    Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone().into_os_string())).unwrap()
}

#[test]
fn s1_26_c3_7_the_trays_quit_asks_for_the_same_stop_as_shutdown() {
    let folder = Scratch::new("s1_26_tray_quit");
    let stop = Stop::new();
    let gateway = Gateway {
        stop: stop.clone(),
        settings_url: "http://127.0.0.1:1/auth?key=k".to_owned(),
        places: places_in(&folder),
        workshop: None,
        registry: Arc::new(StandIn::default()),
        program: None,
    };
    assert!(!*stop.watch().borrow());
    react(Choice::Quit, &gateway);
    assert!(*stop.watch().borrow());
}

#[test]
fn c8_3_s3_3_the_trays_settings_item_opens_the_settings_url() {
    let folder = Scratch::new("c8_3_tray_settings");
    let places = places_in(&folder);
    let url = gateway_secrets::settings_url(4321, "the-key");
    let gateway = Gateway {
        stop: Stop::new(),
        settings_url: url.clone(),
        places: places.clone(),
        workshop: None,
        registry: Arc::new(StandIn::default()),
        program: None,
    };
    react(Choice::Settings, &gateway);
    // Test builds record the URL in place of opening a browser (R-41).
    let opened = fs::read_to_string(places.opened_urls()).unwrap();
    assert_eq!(opened, format!("{url}\n"));
    assert_eq!(url, "http://127.0.0.1:4321/auth?key=the-key");
    // The same opener as `--browser` and a second launch (the owner's bug
    // of 2026-11-21: not Explorer).
    let command = fs::read_to_string(places.opened_commands()).unwrap();
    let (program, args) = gateway_platform::browser_command(&url).unwrap();
    #[cfg(windows)]
    {
        assert!(program.ends_with("rundll32.exe"), "{}", program.display());
        assert_eq!(
            args,
            [
                std::ffi::OsString::from("url.dll,FileProtocolHandler"),
                std::ffi::OsString::from(&url)
            ]
        );
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(program, std::path::PathBuf::from("/usr/bin/open"));
        assert_eq!(args, [std::ffi::OsString::from(&url)]);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        assert!(program.is_absolute(), "{}", program.display());
        let trusted = [
            std::path::PathBuf::from("/usr/bin/xdg-open"),
            std::path::PathBuf::from("/bin/xdg-open"),
            std::path::PathBuf::from("/run/current-system/sw/bin/xdg-open"),
        ];
        assert!(trusted.contains(&program), "{}", program.display());
        assert_eq!(args, [std::ffi::OsString::from(&url)]);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (&args, &url);
    }
    let expected = std::iter::once(program.display().to_string())
        .chain(args.iter().map(|arg| arg.to_string_lossy().into_owned()))
        .collect::<Vec<_>>()
        .join("\t");
    assert_eq!(command, format!("{expected}\n"));
}

#[test]
fn c3_9_choosing_workshop_with_none_beside_starts_nothing() {
    let folder = Scratch::new("c3_9_no_workshop");
    let gateway = Gateway {
        stop: Stop::new(),
        settings_url: String::new(),
        places: places_in(&folder),
        workshop: None,
        registry: Arc::new(StandIn::default()),
        program: None,
    };
    react(Choice::Workshop, &gateway);
    assert!(!*gateway.stop.watch().borrow());
    assert!(!folder.join("home").exists());
}

#[test]
fn s1_24_c3_9_the_icon_goes_when_the_gateway_ends() {
    let feed = Feed::new(&Progress::new());
    // Stands in for the icon's loop, which ends once the feed says so.
    let tray = Tray::spawn(&feed, |feed| {
        while !feed.closing() {
            std::thread::sleep(Duration::from_millis(10));
        }
    })
    .unwrap();
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[test]
fn s1_24_c3_9_a_stop_goes_on_when_the_icon_does_not_go_in_time() {
    let feed = Feed::new(&Progress::new());
    let (release, held) = mpsc::channel::<()>();
    // Stands in for a menu that stays open: the thread does not end.
    let tray = Tray::spawn(&feed, move |_| {
        let _ = held.recv();
    })
    .unwrap();
    let began = Instant::now();
    assert!(!tray.end_now(Duration::from_millis(200)));
    assert!(began.elapsed() < Duration::from_secs(3));
    drop(release);
}

/// The PNG file's CRC-32 (ISO 3309).
fn png_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[test]
fn c3_11_the_linux_desktop_icon_is_a_valid_32_by_32_rgba_png() {
    let icon: &[u8] = include_bytes!("../../assets/runvil-gateway.png");
    assert_eq!(&icon[..8], b"\x89PNG\r\n\x1a\n");
    let mut offset = 8;
    let mut header = None;
    let mut saw_idat = false;
    let mut ended = false;
    while offset < icon.len() {
        assert!(offset + 12 <= icon.len(), "truncated PNG chunk header");
        let length = u32::from_be_bytes(icon[offset..offset + 4].try_into().unwrap()) as usize;
        assert!(offset + 12 + length <= icon.len(), "truncated PNG chunk");
        let kind = &icon[offset + 4..offset + 8];
        let data = &icon[offset + 8..offset + 8 + length];
        let stored = u32::from_be_bytes(
            icon[offset + 8 + length..offset + 12 + length]
                .try_into()
                .unwrap(),
        );
        assert_eq!(
            stored,
            png_crc32(&icon[offset + 4..offset + 8 + length]),
            "bad CRC for chunk {:?}",
            String::from_utf8_lossy(kind)
        );
        match kind {
            b"IHDR" => {
                assert!(header.is_none(), "multiple IHDR chunks");
                header = Some(data);
            }
            b"IDAT" => saw_idat = true,
            b"IEND" => {
                assert_eq!(length, 0);
                ended = true;
            }
            _ => {}
        }
        offset += 12 + length;
        if ended {
            break;
        }
    }
    assert!(ended, "missing IEND");
    assert_eq!(offset, icon.len(), "trailing bytes after IEND");
    assert!(saw_idat, "missing IDAT");
    let header = header.expect("missing IHDR");
    assert_eq!(header.len(), 13);
    assert_eq!(u32::from_be_bytes(header[0..4].try_into().unwrap()), 32);
    assert_eq!(u32::from_be_bytes(header[4..8].try_into().unwrap()), 32);
    assert_eq!(&header[8..13], &[8, 6, 0, 0, 0], "8-bit RGBA, standard PNG");
}

#[cfg(target_os = "linux")]
mod linux_tray {
    use super::super::linux::menu::{MENU_PATH, MenuLayout, create, menu_rows, row_properties};
    use super::super::linux::watcher::{self, Notice, Registration};
    use super::super::linux::{PixelIcon, SNI_PATH, Sni, icon_from_rgba, session_available};
    use super::super::{Choice, Feed, PICTURE, layout};
    use std::ffi::OsString;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn label_of(props: &std::collections::HashMap<String, zbus::OwnedVariant>) -> String {
        String::try_from(props["label"].clone()).unwrap()
    }

    /// A private bus daemon for this test, killed and reaped on drop; it never
    /// touches the user's session bus.
    struct PrivateDaemon(std::process::Child);

    impl Drop for PrivateDaemon {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Starts a private session bus and returns its address and guard.
    fn private_bus() -> Option<(String, PrivateDaemon)> {
        use std::io::BufRead as _;
        use std::process::{Command, Stdio};

        let daemon = ["/usr/bin/dbus-daemon", "/bin/dbus-daemon"]
            .into_iter()
            .map(std::path::Path::new)
            .find(|path| path.is_file())?;
        let mut child = Command::new(daemon)
            .args(["--session", "--nofork", "--print-address=1"])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start private dbus-daemon");
        let stdout = child.stdout.take().expect("dbus-daemon stdout");
        let guard = PrivateDaemon(child);
        let mut address = String::new();
        std::io::BufReader::new(stdout)
            .read_line(&mut address)
            .expect("dbus-daemon address");
        let address = address.trim().to_owned();
        assert!(address.starts_with("unix:"), "{address:?}");
        Some((address, guard))
    }

    /// Calls a D-Bus method on the private bus, panicking on failure.
    async fn call<B>(
        client: &zbus::Connection,
        destination: &str,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Message
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        client
            .call_method(Some(destination), path, Some(interface), method, body)
            .await
            .unwrap()
    }

    async fn check_sni(
        client: &zbus::Connection,
        destination: &str,
        feed: &Feed,
        receiver: &mpsc::Receiver<Choice>,
    ) {
        use std::collections::HashMap;

        let reply = call(
            client,
            destination,
            SNI_PATH,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            &("org.kde.StatusNotifierItem",),
        )
        .await;
        let properties = reply
            .body()
            .deserialize::<HashMap<String, zbus::OwnedVariant>>()
            .unwrap();
        assert_eq!(
            String::try_from(properties["Id"].clone()).unwrap(),
            "runvil-gateway"
        );
        assert_eq!(
            String::try_from(properties["IconName"].clone()).unwrap(),
            ""
        );
        assert!(bool::try_from(properties["ItemIsMenu"].clone()).unwrap());
        assert!(properties.contains_key("IconPixmap"));
        assert!(properties.contains_key("ToolTip"));

        call(
            client,
            destination,
            SNI_PATH,
            "org.kde.StatusNotifierItem",
            "Activate",
            &(0_i32, 0_i32),
        )
        .await;
        assert_eq!(receiver.try_recv().unwrap(), Choice::Settings);
        feed.serving_stopped("Port 52011 is in use".to_owned());
        call(
            client,
            destination,
            SNI_PATH,
            "org.kde.StatusNotifierItem",
            "Activate",
            &(0_i32, 0_i32),
        )
        .await;
        assert!(receiver.try_recv().is_err());
    }

    async fn check_menu(
        client: &zbus::Connection,
        destination: &str,
        receiver: &mpsc::Receiver<Choice>,
    ) {
        let reply = call(
            client,
            destination,
            MENU_PATH,
            "com.canonical.dbusmenu",
            "GetLayout",
            &(0_i32, 1_i32, Vec::<String>::new()),
        )
        .await;
        let (revision, root) = reply.body().deserialize::<(u32, MenuLayout)>().unwrap();
        assert!(revision >= 1);
        assert_eq!(root.id(), 0);
        assert_eq!(root.children_len(), 7);

        let data = || zbus::as_variant::to_owned_variant(&0_i32).unwrap();
        call(
            client,
            destination,
            MENU_PATH,
            "com.canonical.dbusmenu",
            "Event",
            &(1_i32, "clicked", data(), 0_u32),
        )
        .await;
        assert!(
            receiver.try_recv().is_err(),
            "a disabled row ignores clicked"
        );
        call(
            client,
            destination,
            MENU_PATH,
            "com.canonical.dbusmenu",
            "Event",
            &(8_i32, "clicked", data(), 0_u32),
        )
        .await;
        assert_eq!(receiver.try_recv().unwrap(), Choice::Quit);

        // EventGroup returns a single `ai`: the item ids not found. It also
        // clicks the events for items that do exist.
        let events = vec![
            (8_i32, "clicked".to_owned(), data(), 0_u32),
            (99_i32, "clicked".to_owned(), data(), 0_u32),
        ];
        let reply = call(
            client,
            destination,
            MENU_PATH,
            "com.canonical.dbusmenu",
            "EventGroup",
            &(events,),
        )
        .await;
        assert_eq!(reply.body().signature().to_string(), "ai");
        let not_found = reply.body().deserialize::<Vec<i32>>().unwrap();
        assert_eq!(not_found, [99]);
        assert_eq!(receiver.try_recv().unwrap(), Choice::Quit);
    }

    #[test]
    fn c3_9_linux_dbus_signatures_match_sni_and_dbusmenu() {
        assert_eq!(<PixelIcon as zbus::Type>::SIGNATURE.to_string(), "(iiay)");
        assert_eq!(
            <MenuLayout as zbus::Type>::SIGNATURE.to_string(),
            "(ia{sv}av)"
        );
    }

    #[test]
    fn c3_9_sni_icon_converts_rgba_to_argb_network_byte_order() {
        let icon = icon_from_rgba(PICTURE);
        assert_eq!((icon.width, icon.height), (32, 32));
        assert_eq!(icon.data.len(), PICTURE.len());
        let (rgba_pixels, rgba_rest) = PICTURE.as_chunks::<4>();
        let (argb_pixels, argb_rest) = icon.data.as_chunks::<4>();
        assert!(rgba_rest.is_empty() && argb_rest.is_empty());
        for (rgba, argb) in rgba_pixels.iter().zip(argb_pixels) {
            assert_eq!(argb, &[rgba[3], rgba[0], rgba[1], rgba[2]]);
        }
        let mut one = [0_u8; 32 * 32 * 4];
        one[..4].copy_from_slice(&[10, 20, 30, 40]);
        assert_eq!(&icon_from_rgba(&one).data[..4], &[40, 10, 20, 30]);
    }

    #[test]
    fn c3_9_linux_menu_maps_entries_and_sends_chosen_actions() {
        let entries = layout(
            "Running - Qwen3_4B".to_owned(),
            Some("Port 52011 is in use".to_owned()),
            true,
            true,
            true,
        );
        assert_eq!(entries.len(), 8);
        let rows = menu_rows(&entries);
        assert_eq!(rows.len(), 8);
        let status = row_properties(&rows[0]).unwrap();
        assert_eq!(label_of(&status), "Running - Qwen3__4B");
        assert!(!bool::try_from(&status["enabled"]).unwrap());
        let note = row_properties(&rows[1]).unwrap();
        assert_eq!(label_of(&note), "Port 52011 is in use");
        assert!(!bool::try_from(&note["enabled"]).unwrap());
        let workshop = row_properties(&rows[2]).unwrap();
        assert_eq!(label_of(&workshop), "Workshop");
        assert!(bool::try_from(&workshop["enabled"]).unwrap());
        let settings = row_properties(&rows[3]).unwrap();
        assert_eq!(label_of(&settings), "Settings");
        assert!(bool::try_from(&settings["enabled"]).unwrap());
        let separator = row_properties(&rows[4]).unwrap();
        assert_eq!(
            String::try_from(separator["type"].clone()).unwrap(),
            "separator"
        );
        let login = row_properties(&rows[5]).unwrap();
        assert_eq!(label_of(&login), "Launch at Login");
        assert!(bool::try_from(&login["enabled"]).unwrap());
        assert_eq!(
            String::try_from(login["toggle-type"].clone()).unwrap(),
            "checkmark"
        );
        assert_eq!(i32::try_from(&login["toggle-state"]).unwrap(), 1);
        assert_eq!(
            String::try_from(row_properties(&rows[6]).unwrap()["type"].clone()).unwrap(),
            "separator"
        );
        let quit = row_properties(&rows[7]).unwrap();
        assert_eq!(label_of(&quit), "Quit");
        assert!(bool::try_from(&quit["enabled"]).unwrap());

        let (sender, receiver) = mpsc::channel();
        let (_object, handle) = create(entries, sender);
        for (index, expected) in [
            (2, Choice::Workshop),
            (3, Choice::Settings),
            (5, Choice::LaunchAtLogin),
            (7, Choice::Quit),
        ] {
            handle.click(rows[index].id).unwrap();
            assert_eq!(receiver.try_recv().unwrap(), expected);
        }
    }

    #[test]
    fn c3_9_linux_menu_ids_stay_fixed_when_an_error_note_is_inserted() {
        let before = menu_rows(&layout(
            "Running - ready".to_owned(),
            None,
            true,
            false,
            true,
        ));
        let after = menu_rows(&layout(
            "Error - serving stopped".to_owned(),
            Some("Port 52011 is in use".to_owned()),
            true,
            false,
            false,
        ));
        let choice_ids = |rows: &[super::super::linux::menu::MenuRow]| -> Vec<(Choice, i32)> {
            rows.iter()
                .filter_map(|row| row.choice.map(|choice| (choice, row.id)))
                .collect()
        };
        let before_ids = choice_ids(&before);
        let after_ids = choice_ids(&after);
        assert_eq!(before_ids, after_ids);
        for (choice, id) in [
            (Choice::Workshop, 3),
            (Choice::Settings, 4),
            (Choice::LaunchAtLogin, 6),
            (Choice::Quit, 8),
        ] {
            assert!(before_ids.contains(&(choice, id)), "{choice:?} id {id}");
            assert!(after_ids.contains(&(choice, id)), "{choice:?} id {id}");
        }
    }

    #[test]
    fn c3_9_linux_menu_maps_disabled_items_as_disabled() {
        let entries = layout(
            "Error - serving stopped".to_owned(),
            None,
            false,
            false,
            false,
        );
        let rows = menu_rows(&entries);
        assert!(!bool::try_from(&row_properties(&rows[1]).unwrap()["enabled"]).unwrap());
        assert!(!bool::try_from(&row_properties(&rows[2]).unwrap()["enabled"]).unwrap());
        let login = row_properties(&rows[4]).unwrap();
        assert_eq!(i32::try_from(&login["toggle-state"]).unwrap(), 0);
    }

    #[test]
    fn c3_9_linux_menu_ignores_clicks_on_disabled_items() {
        let entries = layout(
            "Error - serving stopped".to_owned(),
            None,
            false,
            false,
            false,
        );
        let rows = menu_rows(&entries);
        let (sender, receiver) = mpsc::channel();
        let (_object, handle) = create(entries, sender);
        // Status, disabled Workshop and disabled Settings (serving stopped).
        for index in [0, 1, 2] {
            handle.click(rows[index].id).unwrap();
        }
        assert!(receiver.try_recv().is_err());
        // Enabled items still dispatch.
        handle.click(rows[6].id).unwrap();
        assert_eq!(receiver.try_recv().unwrap(), Choice::Quit);
    }

    #[test]
    fn c3_9_linux_tray_registration_retries_with_bounded_backoff_and_logs_once() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        assert!(registration.due(start));
        assert_eq!(registration.failed(start), Notice::Waiting);
        assert!(!registration.due(start));
        assert_eq!(registration.next_attempt(), start + watcher::INITIAL_RETRY);
        let mut steps = Vec::new();
        let mut now = registration.next_attempt();
        for _ in 0..6 {
            assert_eq!(registration.failed(now), Notice::None);
            let next = registration.next_attempt();
            steps.push(next - now);
            now = next;
        }
        assert_eq!(
            steps,
            [
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
                Duration::from_secs(4),
                Duration::from_secs(4),
                Duration::from_secs(4),
            ],
            "backoff must be bounded at {:?}",
            watcher::MAX_RETRY
        );
        assert!(registration.due(now));
        assert!(!registration.due(now.checked_sub(Duration::from_millis(1)).unwrap()));
        now += watcher::MAX_RETRY;
        assert!(registration.due(now));
        assert_eq!(registration.succeeded(), Notice::Registered);
        assert_eq!(registration.succeeded(), Notice::None);
        assert!(!registration.due(now + Duration::from_secs(3600)));
    }

    #[test]
    fn c3_9_linux_tray_registration_re_registers_when_the_watcher_changes() {
        let start = Instant::now();
        let mut registration = Registration::new(start);
        assert_eq!(registration.succeeded(), Notice::Registered);
        assert!(!registration.due(start + Duration::from_secs(3600)));

        // The panel restarts and a new watcher owns the name: register again
        // at once even though the item was registered before.
        let changed = start + Duration::from_secs(10);
        registration.watcher_changed(changed, true);
        assert!(registration.due(changed));
        assert_eq!(registration.succeeded(), Notice::Registered);
        assert!(!registration.due(changed + Duration::from_secs(1)));

        // The owner vanished: wait a retry step before trying again, then log
        // the wait once.
        let gone = changed + Duration::from_secs(2);
        registration.watcher_changed(gone, false);
        assert!(!registration.due(gone));
        assert!(registration.due(gone + watcher::INITIAL_RETRY));
        assert_eq!(
            registration.failed(gone + watcher::INITIAL_RETRY),
            Notice::Waiting
        );
        assert_eq!(
            registration.failed(gone + watcher::INITIAL_RETRY + watcher::INITIAL_RETRY),
            Notice::None
        );
    }

    #[test]
    fn c3_9_linux_session_detection_reports_headless_without_display_or_bus() {
        let none: &dyn Fn(&str) -> Option<OsString> = &|_| None;
        assert!(!session_available(none));
        let empty: &dyn Fn(&str) -> Option<OsString> = &|_| Some(OsString::new());
        assert!(!session_available(empty));
        for name in ["DISPLAY", "WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS"] {
            let only = |asked: &str| (asked == name).then(|| OsString::from("set"));
            assert!(session_available(&only), "{name}");
        }
        let unknown: &dyn Fn(&str) -> Option<OsString> =
            &|asked| (asked == "UNRELATED").then(|| OsString::from("set"));
        assert!(!session_available(unknown));
    }

    #[test]
    fn c3_9_linux_isolated_bus_round_trips_sni_and_dbusmenu() {
        use crate::progress::Progress;

        let Some((address, _private_daemon)) = private_bus() else {
            return;
        };
        let progress = Progress::new();
        let feed = Feed::new(&progress);
        feed.started().done();
        let entries = layout("Running - ready".to_owned(), None, true, true, true);
        let (menu_choices, menu_receiver) = mpsc::channel();
        let (menu_object, _menu_handle) = create(entries, menu_choices);
        let (sni_choices, sni_receiver) = mpsc::channel();
        let sni = Sni::new(&feed, sni_choices);

        zbus::block_on(async {
            let server = zbus::connection::Builder::address(address.as_str())
                .serve_at(SNI_PATH, sni)
                .serve_at(MENU_PATH, menu_object)
                .build()
                .await
                .unwrap();
            let destination = server.unique_name().unwrap().to_string();
            let client = zbus::connection::Builder::address(address.as_str())
                .build()
                .await
                .unwrap();
            check_sni(&client, &destination, &feed, &sni_receiver).await;
            check_menu(&client, &destination, &menu_receiver).await;
        });
    }
}
