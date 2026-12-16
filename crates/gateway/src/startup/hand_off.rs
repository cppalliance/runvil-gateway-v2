//! Handing the owner the Settings page: printing the
//! Settings URL (`--print-url`) and opening it in the default browser
//! (`--browser`, and a second launch), once a Gateway serves.
//!
//! Test builds (the test safeguard's, R-41) never open a browser: they add
//! the URL as a line to `test-opened-urls.txt` in the state folder, and the
//! program and arguments a release build would start for it as a line to
//! `test-opened-commands.txt` there; the safeguard has checked that folder
//! is inside the test's temporary folder, and the tests read them there.

use crate::startup::cli::Launch;
use crate::startup::places::Places;
use gateway_secrets::settings_url;
use std::io;
use std::io::Write as _;
/// What a launch does with the Settings URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::startup) struct Steps {
    /// Print it on standard output.
    pub(in crate::startup) print: bool,
    /// Open it in the default browser.
    pub(in crate::startup) open: bool,
}

/// When a launch hands over the Settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum When {
    /// It serves itself, and has just published `gateway.json`.
    Serving,
    /// It found another Gateway live at its first look.
    AlreadyLive,
    /// It waited for another Gateway that was still starting: it raced
    /// that start (as Workshop's launches may) rather than being a second
    /// launch beside a live one.
    CameLive,
}

/// What `launch` does with the Settings URL at `when`: serving, what
/// `--print-url` and `--browser` ask; beside a Gateway already
/// live, it opens the page unless it was asked to print the URL instead;
/// after waiting for one that was starting, it opens nothing; and
/// it never opens a browser under `--login`.
pub(in crate::startup) fn steps(launch: Launch, when: When) -> Steps {
    let open = match when {
        When::Serving => launch.browser,
        When::AlreadyLive => launch.browser || !launch.print_url,
        When::CameLive => false,
    };
    Steps {
        print: launch.print_url,
        open: open && !launch.login,
    }
}

/// Does what `launch` asks with the Settings URL of the Gateway serving on
/// `port` with `key` (this one when [`When::Serving`]). A failure is
/// logged, without the URL, which holds the key, and changes nothing else.
pub(crate) fn hand_off(launch: Launch, when: When, port: u16, key: &str, places: &Places) {
    let todo = steps(launch, when);
    let url = settings_url(port, key);
    if todo.print {
        match print_line(&url) {
            Ok(()) => tracing::info!("printed the Settings URL on standard output"),
            Err(error) => tracing::warn!("cannot print the Settings URL: {error}"),
        }
    }
    let unless_login = Launch {
        login: false,
        ..launch
    };
    if launch.login && steps(unless_login, when).open {
        tracing::info!("launched with --login: the Settings page is not opened");
    }
    if when == When::CameLive && steps(launch, When::AlreadyLive).open {
        tracing::info!(
            "the Gateway was still starting when this launch began: the Settings page is not opened"
        );
    }
    if todo.open {
        match open(&url, places) {
            Ok(()) => tracing::info!("opened the Settings page in the default browser"),
            Err(error) => tracing::warn!(
                "cannot open the Settings page in the default browser: {error}; `runvil-gateway --print-url` prints its address"
            ),
        }
    }
}

/// Writes `line` to standard output, on a line of its own and at once, so
/// it never mixes with a log line there.
fn print_line(line: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(format!("{line}\n").as_bytes())?;
    out.flush()
}

/// Opens `url` in the default browser, detached from the Gateway so the
/// browser stays open after it (`gateway_platform::process`). Test builds add it
/// to the record the tests read instead (see the module), and the program
/// and arguments a release build would start for it to a second record.
#[cfg(debug_assertions)]
pub(in crate::startup) fn open(url: &str, places: &Places) -> Result<(), String> {
    let (program, args) =
        gateway_platform::browser_command(url).map_err(|error| error.to_string())?;
    let command = std::iter::once(program.into_os_string())
        .chain(args)
        .map(|part| part.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("\t");
    record(&places.opened_urls(), url, places)?;
    record(&places.opened_commands(), &command, places)
}

/// Test builds: adds `line` to the record at `path`.
#[cfg(debug_assertions)]
fn record(path: &std::path::Path, line: &str, places: &Places) -> Result<(), String> {
    let written = std::fs::create_dir_all(&places.state_dir).and_then(|()| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        file.write_all(format!("{line}\n").as_bytes())
    });
    written.map_err(|error| format!("cannot record it in {}: {error}", path.display()))
}

/// Opens `url` in the default browser, detached from the Gateway so the
/// browser stays open after it (`gateway_platform::process`).
#[cfg(not(debug_assertions))]
pub(in crate::startup) fn open(url: &str, _: &Places) -> Result<(), String> {
    gateway_platform::open_url_detached(url).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{Launch, Steps, When, steps};

    const fn launch(print_url: bool, browser: bool, login: bool) -> Launch {
        Launch {
            print_url,
            browser,
            login,
            no_tray: false,
        }
    }

    const fn did(print: bool, open: bool) -> Steps {
        Steps { print, open }
    }

    #[test]
    fn a_serving_launch_prints_and_opens_only_when_asked() {
        for (asked, expected) in [
            (launch(false, false, false), did(false, false)),
            (launch(true, false, false), did(true, false)),
            (launch(false, true, false), did(false, true)),
            (launch(true, true, false), did(true, true)),
            (launch(false, true, true), did(false, false)),
            (launch(false, false, true), did(false, false)),
        ] {
            assert_eq!(steps(asked, When::Serving), expected, "{asked:?}");
        }
    }

    #[test]
    fn a_second_launch_opens_the_page_unless_asked_to_print_or_at_login() {
        for (asked, expected) in [
            (launch(false, false, false), did(false, true)),
            (launch(false, true, false), did(false, true)),
            (launch(true, false, false), did(true, false)),
            (launch(true, true, false), did(true, true)),
            (launch(false, false, true), did(false, false)),
            (launch(false, true, true), did(false, false)),
        ] {
            assert_eq!(steps(asked, When::AlreadyLive), expected, "{asked:?}");
        }
    }

    #[test]
    fn a_launch_that_waited_for_a_starting_gateway_only_prints() {
        for print_url in [false, true] {
            for browser in [false, true] {
                for login in [false, true] {
                    let asked = launch(print_url, browser, login);
                    assert_eq!(
                        steps(asked, When::CameLive),
                        did(print_url, false),
                        "{asked:?}"
                    );
                }
            }
        }
    }
}
