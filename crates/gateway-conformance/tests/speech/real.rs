//! The real-speech check: the built Gateway
//! with the real speech runtime, its real pins and the real binding (no
//! stand-in switch), on the processor (`whisper_backend = "cpu"`). The
//! runtime zip and the voice-activity model are served from the fake Hugging
//! Face through the link stand-in, so nothing reaches the internet; the two
//! recommended speech models are files on this computer with their pins
//! (S-23.3). whisper.cpp's public sample `jfk.wav` (CLAUDE.md, decision 625)
//! is read here without a library, turned from 16 kHz into 24 kHz PCM16 and
//! sent as 100 ms appends.
//!
//! The test runs only in the real suite (`cargo nextest run --profile
//! real`), never beside the quick suite, and passes quietly unless
//! `RUNVIL_GATEWAY_TEST_SPEECH_FILES` names the folder holding
//! `whisper-b4938-<build>.zip`, `ggml-silero-v6.2.0.bin`,
//! `ggml-base.en.bin`, `ggml-small.en.bin` and `jfk.wav`. That folder is
//! only read; the Gateway's own home is a temporary folder, removed
//! afterwards.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::request;
use gateway_conformance::{GatewayCommand, RunningGateway, TestHome, fake_exe, select_profile};
use gateway_fakes::FakeServer;
use gateway_fakes::hf::{self, HfConfig};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use super::kit::{
    ACCURATE_FILE, FAST_FILE, RUNTIME_REPO, VAD_FILE, VAD_REPO, cpu_build, hf_root, log, read,
    zip_key, zip_name,
};
use super::live::{Socket, append, assert_exact_keys, audio, block_on, open_keyed, send, update};

/// The recommended models' pins (S-23.3).
const FAST_PIN: &str = "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002";
const ACCURATE_PIN: &str = "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d";

/// How long the real speech load may take.
const LOAD_LIMIT: Duration = Duration::from_secs(600);

/// How long the accurate pass on the processor may take.
const RESULT_WAIT: Duration = Duration::from_secs(300);

/// The worst `/health` time a large append may cause (PLAN-32.md section
/// 7, the one-thread risk).
const HEALTH_LIMIT: Duration = Duration::from_secs(1);

/// The words whisper must hear in `jfk.wav`.
const SPOKEN: &str = "ask not what your country can do for you";

/// The hypothesis event (S-23.1).
const HYPOTHESIS: &str = "conversation.item.input_audio_transcription.hypothesis";

/// The folder named on the test runner, or `None` (and a note).
fn files() -> Option<PathBuf> {
    let Some(folder) = std::env::var_os("RUNVIL_GATEWAY_TEST_SPEECH_FILES") else {
        eprintln!("skipped: set RUNVIL_GATEWAY_TEST_SPEECH_FILES to run it");
        return None;
    };
    let folder = PathBuf::from(folder);
    assert!(folder.is_dir(), "no folder at {}", folder.display());
    Some(folder)
}

/// `path` as a TOML string's text.
fn toml_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// A long vocabulary: more terms than either pass's prompt room holds.
fn long_vocabulary() -> String {
    let terms: Vec<String> = (1..=300).map(|n| format!("\"Runvil{n:03}\"")).collect();
    format!("vocabulary = [{}]", terms.join(", "))
}

/// A Gateway in a fresh home on the real files: the zip and the
/// voice-activity model served by the fake, the models used in place.
struct Real {
    gateway: RunningGateway,
    found: Discovery,
    hf: FakeServer,
    home: TestHome,
}

fn start(folder: &Path) -> Real {
    let home = TestHome::new("real_speech").unwrap();
    let root = hf_root(&home);
    let build = cpu_build();
    let zip = fs::read(folder.join(zip_name(build))).unwrap();
    let key = zip_key(build);
    hf::add_file(&root, RUNTIME_REPO, &key[RUNTIME_REPO.len() + 1..], &zip).unwrap();
    let vad = fs::read(folder.join(VAD_FILE)).unwrap();
    hf::add_file(&root, VAD_REPO, VAD_FILE, &vad).unwrap();
    hf::write_config(&root, &HfConfig::default()).unwrap();
    let hf = FakeServer::start(&fake_exe("fake-hf").unwrap(), &root).unwrap();
    let settings = settings_path(&home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(
        &settings,
        format!(
            "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"real-speech-key\"\n\n\
             [hf]\nbase_url = \"{}\"\n\n[stt]\nwhisper_backend = \"cpu\"\n{}\n\n\
             [[stt_model]]\nname = \"whisper-base-en\"\nrole = \"interim\"\nsource = \"{}\"\nsha256 = \"{FAST_PIN}\"\n\n\
             [[stt_model]]\nname = \"whisper-small-en\"\nrole = \"final\"\nsource = \"{}\"\nsha256 = \"{ACCURATE_PIN}\"\n\n\
             [[profile]]\nname = \"speech\"\nmodels = [\"whisper-base-en\", \"whisper-small-en\"]\n",
            hf.url(),
            long_vocabulary(),
            toml_path(&folder.join(FAST_FILE)),
            toml_path(&folder.join(ACCURATE_FILE)),
        ),
    )
    .unwrap();
    select_profile(&settings, "speech").unwrap();
    let command = GatewayCommand::new(&home).env("RUNVIL_GATEWAY_TEST_LINK_ORIGIN", hf.url());
    let (gateway, found) = start_live(&home, command).unwrap();
    Real {
        gateway,
        found,
        hf,
        home,
    }
}

/// Waits until speech is ready; the status then. A failed load fails the
/// test with the log.
fn wait_for_ready(real: &Real) -> Value {
    let started = Instant::now();
    loop {
        let status = read(&real.found, "/admin/status");
        if status["speech"]["ready"] == true {
            eprintln!("speech ready after {:?}", started.elapsed());
            return status;
        }
        let log = log(&real.home);
        assert!(
            !log.contains("speech failed to load"),
            "the speech load failed:\n{log}"
        );
        assert!(started.elapsed() < LOAD_LIMIT, "not ready:\n{log}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn finish(real: Real) {
    real.gateway.kill().unwrap();
    real.hf.stop().unwrap();
    real.home.remove().unwrap();
}

/// The samples of a 16-bit mono WAV file at 16 kHz, read from its chunks.
fn wav_samples(bytes: &[u8]) -> Vec<i16> {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut at = 12;
    let mut format = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        if id == b"fmt " {
            let word = |offset: usize| u16::from_le_bytes([body[offset], body[offset + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            format = Some((word(0), word(2), rate, word(14)));
        } else if id == b"data" {
            assert_eq!(format, Some((1, 1, 16_000, 16)), "16 kHz mono PCM16");
            return body
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| i16::from_le_bytes(*pair))
                .collect();
        }
        at += 8 + size + size % 2;
    }
    panic!("no data chunk");
}

/// 16 kHz samples as 24 kHz, by straight lines between neighbours.
fn to_24_khz(samples: &[i16]) -> Vec<i16> {
    let count = samples.len() * 3 / 2;
    (0..count)
        .map(|index| {
            let place = index * 2;
            let (whole, part) = (place / 3, place % 3);
            let here = i32::from(samples[whole]);
            let next = i32::from(*samples.get(whole + 1).unwrap_or(&samples[whole]));
            let part = i32::try_from(part).unwrap();
            i16::try_from((here * (3 - part) + next * part) / 3).unwrap()
        })
        .collect()
}

/// Reads server events until `deadline`, each checked for its exact keys
/// (C-9.3), into `events`; true when one of type `kind` came.
async fn read_until(
    socket: &mut Socket,
    deadline: tokio::time::Instant,
    events: &mut Vec<Value>,
    kind: Option<&str>,
) -> bool {
    while let Ok(frame) = tokio::time::timeout_at(deadline, socket.next()).await {
        match frame {
            Some(Ok(Message::Text(text))) => {
                let event: Value = serde_json::from_str(text.as_str()).unwrap();
                assert_exact_keys(&event);
                let done = kind.is_some_and(|kind| event["type"] == kind);
                events.push(event);
                if done {
                    return true;
                }
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            other => panic!("a server event, not {other:?}"),
        }
    }
    false
}

/// Lower case, letters, digits and single spaces only.
fn plain(text: &str) -> String {
    let kept: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Sends `samples` (24 kHz) as 100 ms appends at the pace of speech, with
/// the hypothesis event asked for, then commits; every event received.
async fn dictate(socket: &mut Socket, samples: &[i16]) -> Vec<Value> {
    let mut events = Vec::new();
    for piece in samples.chunks(2_400) {
        append(socket, &audio(piece)).await;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(100);
        read_until(socket, deadline, &mut events, None).await;
    }
    send(socket, &json!({"type": "input_audio_buffer.commit"})).await;
    let deadline = tokio::time::Instant::now() + RESULT_WAIT;
    let kind = "conversation.item.input_audio_transcription.completed";
    let done = read_until(socket, deadline, &mut events, Some(kind)).await;
    assert!(done, "no completed transcript: {events:#?}");
    events
}

/// The worst `/health` time while `work` runs, polled every 20 ms from
/// another thread.
fn worst_health<T>(port: u16, work: impl FnOnce() -> T) -> (T, Duration) {
    let stop = Arc::new(AtomicBool::new(false));
    let poller = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let mut worst = Duration::ZERO;
            while !stop.load(Ordering::Relaxed) {
                let started = Instant::now();
                let answer = request(port, "GET", "/health", &[]).unwrap();
                assert_eq!(answer.status, 200);
                worst = worst.max(started.elapsed());
                std::thread::sleep(Duration::from_millis(20));
            }
            worst
        })
    };
    let result = work();
    stop.store(true, Ordering::Relaxed);
    (result, poller.join().unwrap())
}

#[test]
fn s23_2_s23_4_s23_5_s23_6_s23_7_c9_1_c9_3_real_speech_on_the_processor_transcribes_jfk() {
    let Some(folder) = files() else {
        return;
    };
    let samples = to_24_khz(&wav_samples(&fs::read(folder.join("jfk.wav")).unwrap()));
    let real = start(&folder);
    let status = wait_for_ready(&real);
    // The processor build: no graphics card (S-23.4, S-23.6).
    assert_eq!(
        status["speech"],
        json!({"configured": true, "ready": true, "gpu": false})
    );
    let found = &real.found;
    let events = block_on(async {
        let mut socket = open_keyed(found).await;
        let mut created = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        assert!(read_until(&mut socket, deadline, &mut created, Some("session.created")).await);
        update(&mut socket, true).await;
        dictate(&mut socket, &samples).await
    });
    let errors: Vec<&Value> = events.iter().filter(|e| e["type"] == "error").collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // Growing text while it records (S-23.1, S-23.7).
    let hypotheses: Vec<String> = events
        .iter()
        .filter(|event| event["type"] == HYPOTHESIS)
        .map(|event| event["transcript"].as_str().unwrap().to_owned())
        .filter(|text| !text.trim().is_empty())
        .collect();
    eprintln!("hypotheses: {hypotheses:#?}");
    assert!(hypotheses.len() >= 2, "{events:#?}");
    assert!(
        hypotheses.last().unwrap().len() > hypotheses[0].len(),
        "{hypotheses:#?}"
    );
    let completed = events.last().unwrap();
    let transcript = completed["transcript"].as_str().unwrap();
    let seconds = completed["usage"]["seconds"].as_f64().unwrap();
    eprintln!("transcript: {transcript:?}\nusage.seconds: {seconds}");
    assert!(plain(transcript).contains(SPOKEN), "{completed}");
    assert_eq!(completed["usage"]["type"], "duration");
    assert!((10.0..=12.0).contains(&seconds), "{completed}");
    // The long vocabulary was cut, with the warning in the log (S-23.2).
    let log = log(&real.home);
    let warning = log
        .lines()
        .find(|line| line.contains("[stt] vocabulary cut to fit"))
        .unwrap_or_else(|| panic!("no vocabulary warning:\n{log}"));
    eprintln!("warning: {warning}");
    // One 30-second append does not hold up other requests for long (the
    // one-thread risksection 7).
    let thirty: Vec<i16> = samples.iter().copied().cycle().take(24_000 * 30).collect();
    let (events, worst) = worst_health(found.port, || {
        block_on(async {
            let mut socket = open_keyed(found).await;
            let mut events = Vec::new();
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            assert!(read_until(&mut socket, deadline, &mut events, Some("session.created")).await);
            append(&mut socket, &audio(&thirty)).await;
            // The answer to an update comes after the append is handled.
            let event = json!({"type": "session.update", "session": {"type": "transcription"}});
            send(&mut socket, &event).await;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
            assert!(read_until(&mut socket, deadline, &mut events, Some("session.updated")).await);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            read_until(&mut socket, deadline, &mut events, None).await;
            events
        })
    });
    eprintln!("worst /health time around a 30-second append: {worst:?}");
    let errors: Vec<&Value> = events.iter().filter(|e| e["type"] == "error").collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(worst < HEALTH_LIMIT, "/health took {worst:?}");
    finish(real);
}
