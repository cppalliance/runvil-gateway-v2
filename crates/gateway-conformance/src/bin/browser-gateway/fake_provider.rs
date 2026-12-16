//! The fake provider `browser-gateway --fake-provider` starts (milestones
//! 16.8 and 16.13): `fake-provider` of `gateway-fakes`, in the test folder.
//! It serves the Gateway's cloud model sheet with two providers:
//! [`PROVIDER_ID`] ("Fake AI"), whose `openai_base_url` is the fake itself,
//! answered with [`REPLY`] on `POST <any>/chat/completions`; and
//! [`ANTHROPIC_ID`] ("Anthropic", no OpenAI-style address: the page connects
//! it in its own format, decision 477), answered on `POST <any>/messages`
//! as Anthropic answers, with [`ANTHROPIC_TEXT`]; and [`GEMINI_ID`]
//! ("Google Gemini", which the page connects in Google's own format,
//! decision 627), answered on `POST <any>/models/<model>:streamGenerateContent`
//! as Google answers, with [`GEMINI_TEXT`]. Every connection's address (the
//! fake's) is written into `gateway.toml` by hand, with no key and no
//! models.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gateway_conformance::discovery::settings_path;
use gateway_conformance::{HarnessError, TestHome, fake_exe};

/// The OpenAI-style fake provider's name in the sheet, which the page uses
/// as the connection's id.
pub(crate) const PROVIDER_ID: &str = "fakeai";

/// The fake provider's answer to every OpenAI-style chat.
const REPLY: &str = "Hello from the fake provider.";

/// Anthropic's name in the sheet and in the built-in list.
pub(crate) const ANTHROPIC_ID: &str = "anthropic";

/// The pieces of the fake Anthropic's answer (`text_delta` when streamed).
const ANTHROPIC_TEXT: [&str; 2] = ["Hello from ", "the fake Anthropic."];

/// Google Gemini's name in the sheet and in the built-in list.
pub(crate) const GEMINI_ID: &str = "gemini";

/// The pieces of the fake Gemini's answer (one event each when streamed).
const GEMINI_TEXT: [&str; 2] = ["Hello from ", "the fake Gemini."];

/// How long the fake provider may take to say where it listens, and to
/// stop once its input ends.
const PROVIDER_WAIT: Duration = Duration::from_secs(20);

/// One chat model of the sheet, `context` tokens long.
fn sheet_model(id: &str, display_name: &str, family: &str, context: u64) -> serde_json::Value {
    serde_json::json!({
        "id": id, "display_name": display_name, "family": family,
        "variant_of": null, "variant": null, "kind": "chat",
        "context_window": context, "max_output": 8_192, "languages": [],
        "images": false, "pdf_input": false, "video_input": false,
        "audio_input": false, "batch": false, "citations": false,
        "code_execution": false, "structured_outputs": false,
        "tool_calling": false,
        "thinking": {"supported": false, "enabled": false, "adaptive": false},
        "effort_levels": [], "default_effort": null, "pricing": null,
        "deprecation": null, "released_at": "2026-11-01"
    })
}

/// The cloud model sheet the fake provider serves: the
/// OpenAI-style provider at `base_url` with one chat model of 128K,
/// Anthropic with one Claude model of 200K and no OpenAI-style address, and
/// Google Gemini with one model of 1M and Google's OpenAI-style address,
/// which the page no longer sends.
pub(crate) fn sheet_text(base_url: &str) -> String {
    let at = "2026-11-26T00:00:00Z";
    serde_json::json!({
        "schema_version": 1,
        "generated_at": at,
        "providers": {
            PROVIDER_ID: {
                "display_name": "Fake AI", "tier": "niche", "status": "ok",
                "fetched_at": at, "openai_base_url": base_url,
                "env_vars": [{"name": "FAKEAI_API_KEY", "role": "key", "default": null}],
                "models": [sheet_model("fake-chat-1", "Fake Chat 1", "fake", 131_072)]
            },
            ANTHROPIC_ID: {
                "display_name": "Anthropic", "tier": "prime", "status": "ok",
                "fetched_at": at, "openai_base_url": null,
                "env_vars": [{"name": "ANTHROPIC_API_KEY", "role": "key", "default": null}],
                "models": [sheet_model("claude-test-1", "Claude Test 1", "claude", 200_000)]
            },
            GEMINI_ID: {
                "display_name": "Google Gemini", "tier": "prime", "status": "ok",
                "fetched_at": at,
                "openai_base_url": "https://generativelanguage.googleapis.com/v1beta/openai/",
                "env_vars": [{"name": "GEMINI_API_KEY", "role": "key", "default": null}],
                "models": [sheet_model("gemini-test-1", "Gemini Test 1", "gemini", 1_048_576)]
            }
        }
    })
    .to_string()
}

/// A file error at `path`.
fn io_error(action: &'static str, path: &Path, source: std::io::Error) -> HarnessError {
    HarnessError::Io {
        action,
        path: path.to_owned(),
        source,
    }
}

/// The running fake provider.
pub(crate) struct FakeProvider {
    /// Its process; its input ending stops it.
    child: Child,
    /// `http://127.0.0.1:<port>`.
    pub(crate) url: String,
    /// Its folder, inside the test folder.
    pub(crate) root: PathBuf,
}

impl FakeProvider {
    /// Starts it in `<test folder>/provider` and gives it its settings.
    pub(crate) fn start(home: &TestHome) -> Result<Self, HarnessError> {
        let root = home.root().join("provider");
        std::fs::create_dir_all(&root).map_err(|source| io_error("make", &root, source))?;
        let exe = fake_exe("fake-provider")?;
        let mut child = Command::new(&exe)
            .arg("--root")
            .arg(&root)
            .args(["--port", "0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|source| io_error("start", &exe, source))?;
        let (send, receive) = mpsc::channel();
        if let Some(output) = child.stdout.take() {
            std::thread::spawn(move || {
                // The first line says where it listens; the rest is read
                // only so that its output never fills up.
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let _ = send.send(line);
                }
            });
        }
        let first = receive.recv_timeout(PROVIDER_WAIT).unwrap_or_default();
        let Some(port) = first
            .strip_prefix("listening on http://127.0.0.1:")
            .and_then(|port| port.trim().parse::<u16>().ok())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(HarnessError::Executable(format!(
                "{} printed {first:?} instead of where it listens",
                exe.display()
            )));
        };
        let provider = Self {
            child,
            url: format!("http://127.0.0.1:{port}"),
            root,
        };
        let settings = serde_json::json!({
            "reply": REPLY,
            "anthropic": {"text": ANTHROPIC_TEXT},
            "gemini": {"text": GEMINI_TEXT},
            "rules": [{
                "method": "GET", "path_prefix": "/sheet.json", "status": 200,
                "headers": {"content-type": "application/json"},
                "body": sheet_text(&provider.base_url()),
            }],
        });
        let file = provider.root.join("fake-provider.json");
        if let Err(source) = std::fs::write(&file, settings.to_string()) {
            let _ = provider.stop();
            return Err(io_error("write", &file, source));
        }
        Ok(provider)
    }

    /// Its address, as the sheet and `gateway.toml` name it.
    fn base_url(&self) -> String {
        format!("{}/v1", self.url)
    }

    /// Where the Gateway downloads the sheet from.
    pub(crate) fn sheet_url(&self) -> String {
        format!("{}/sheet.json", self.url)
    }

    /// Writes every connection's address (the fake's) into `home`'s
    /// `gateway.toml`, as an owner writes a local server's by hand,
    /// with no key and no models: the page connects them.
    /// Anthropic's and Gemini's are in their own formats, so the page sends
    /// no address and the Gateway keeps these.
    pub(crate) fn write_by_hand(&self, home: &TestHome) -> Result<(), HarnessError> {
        let settings = settings_path(home);
        let text = std::fs::read_to_string(&settings)
            .map_err(|source| io_error("read", &settings, source))?;
        let base_url = self.base_url();
        let text = format!(
            "{text}\n[[endpoint]]\nid = \"{PROVIDER_ID}\"\nprotocol = \"openai\"\nbase_url = \"{base_url}\"\n\
             \n[[endpoint]]\nid = \"{ANTHROPIC_ID}\"\nprotocol = \"anthropic\"\nbase_url = \"{base_url}\"\n\
             \n[[endpoint]]\nid = \"{GEMINI_ID}\"\nprotocol = \"gemini\"\nbase_url = \"{base_url}\"\n"
        );
        std::fs::write(&settings, text).map_err(|source| io_error("write", &settings, source))
    }

    /// Stops it: its input ends, and if it is still running after
    /// [`PROVIDER_WAIT`], it is ended by its handle.
    pub(crate) fn stop(mut self) -> Result<(), HarnessError> {
        drop(self.child.stdin.take());
        let deadline = Instant::now() + PROVIDER_WAIT;
        let stopped = || {
            io_error(
                "stop",
                Path::new("fake-provider"),
                std::io::Error::other("it did not stop"),
            )
        };
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return Err(stopped());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ANTHROPIC_ID, GEMINI_ID, PROVIDER_ID, sheet_text};

    #[test]
    fn the_fake_sheet_names_the_fake_providers_address_and_anthropic() {
        let sheet: serde_json::Value =
            serde_json::from_str(&sheet_text("http://127.0.0.1:5/v1")).unwrap();
        assert_eq!(sheet["schema_version"], 1);
        let provider = &sheet["providers"][PROVIDER_ID];
        assert_eq!(provider["openai_base_url"], "http://127.0.0.1:5/v1");
        assert_eq!(provider["models"][0]["kind"], "chat");
        assert!(provider["models"][0]["context_window"].as_u64().unwrap() >= 32_768);
        let anthropic = &sheet["providers"][ANTHROPIC_ID];
        assert!(
            anthropic["openai_base_url"].is_null(),
            "connected in its own format"
        );
        assert_eq!(anthropic["models"][0]["id"], "claude-test-1");
        assert!(anthropic["models"][0]["context_window"].as_u64().unwrap() >= 32_768);
        assert_eq!(
            sheet["providers"][GEMINI_ID]["models"][0]["id"],
            "gemini-test-1"
        );
    }
}
