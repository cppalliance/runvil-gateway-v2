use super::LIMITS;
use super::Tools;
use super::amd_targets;
use super::gfx_targets;
use super::names_mean;
use super::nvidia_cards;
use super::vendor_ids;
use super::vendors_mean;
use crate::llama::scratch::Scratch;
use crate::system::nvidia;
use std::ffi::OsString;
use std::fs;
use std::time::Duration;
#[cfg(windows)]
use std::time::Instant;
fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn s13_5_adapter_names_mean_intel_or_amd() {
    assert_eq!(
        names_mean(&names(&["Intel(R) Arc(TM) 140V GPU (16GB)"])),
        (true, false)
    );
    assert_eq!(
        names_mean(&names(&["AMD Radeon(TM) Graphics"])),
        (false, true)
    );
    assert_eq!(names_mean(&names(&["RADEON RX 7900 XTX"])), (false, true));
    assert_eq!(
        names_mean(&names(&["INTEL UHD Graphics", "amd something"])),
        (true, true)
    );
    assert_eq!(
        names_mean(&names(&[
            "NVIDIA GeForce RTX 4090",
            "Microsoft Basic Display Adapter"
        ])),
        (false, false)
    );
    assert_eq!(names_mean(&[]), (false, false));
}

#[test]
fn s13_5_linux_vendor_ids() {
    let dir = Scratch::new("drm");
    for (card, id) in [
        ("card0", "0x8086\n"),
        ("card1", "0X1002"),
        ("card2", "0x10de"),
    ] {
        let device = dir.join(card).join("device");
        fs::create_dir_all(&device).unwrap();
        fs::write(device.join("vendor"), id).unwrap();
    }
    // A folder without a vendor file is skipped.
    fs::create_dir_all(dir.join("renderD128")).unwrap();
    let mut ids = vendor_ids(dir.path());
    ids.sort();
    assert_eq!(ids, ["0x1002", "0x10de", "0x8086"]);
    assert_eq!(vendors_mean(&ids), (true, true));
    assert_eq!(vendors_mean(&names(&["0x10de"])), (false, false));
    assert!(vendor_ids(&dir.join("missing")).is_empty());
}

#[test]
fn s13_5_amd_targets_are_the_gfx_words() {
    let output = "\
Name:                    gfx1100
  Name:                    amdgcn-amd-amdhsa--gfx1100
gcnArchName:             gfx90a:sramecc+:xnack-
Marketing Name:          AMD Radeon RX 7900 XTX
gfx: not a target, GFX1030 is";
    assert_eq!(gfx_targets(output), ["gfx1100", "gfx90a", "gfx1030"]);
    assert!(gfx_targets("no targets here").is_empty());
}

#[test]
fn s13_5_a_missing_tool_adds_nothing() {
    let dir = Scratch::new("missing-tools");
    fs::create_dir(dir.join("empty")).unwrap();
    let tools = Tools {
        nvidia: nvidia::Places {
            variable: Some(OsString::from(dir.join(nvidia::PROGRAM))),
            ..nvidia::Places::default()
        },
        path: Some(dir.join("empty").into_os_string()),
    };
    assert_eq!(
        nvidia_cards(&tools.nvidia, LIMITS.nvidia),
        (Vec::new(), None)
    );
    assert!(amd_targets(&tools, true, LIMITS.amd).is_empty());
}

#[test]
fn s13_5_each_tool_has_its_time_limit() {
    // OVERNIGHT-DECISIONS.md 177: nvidia-smi gets S-12.2's 10 s, the
    // adapter names S-13.5's 15 s, hipinfo and rocminfo 15 s too.
    assert_eq!(LIMITS.nvidia, Duration::from_secs(10));
    assert_eq!(LIMITS.adapters, Duration::from_secs(15));
    assert_eq!(LIMITS.amd, Duration::from_secs(15));
}

/// A stand-in `nvidia-smi` in `dir`: a batch file that notes each run in
/// `runs.txt` beside it, then runs `body`.
#[cfg(windows)]
fn stand_in(dir: &Scratch, body: &str) -> nvidia::Places {
    let program = dir.join("nvidia-smi.cmd");
    fs::write(
        &program,
        format!("@echo off\r\necho(run>>\"%~dp0runs.txt\"\r\n{body}\r\n"),
    )
    .unwrap();
    nvidia::Places {
        variable: Some(program.into_os_string()),
        ..nvidia::Places::default()
    }
}

/// How many times the stand-in in `dir` ran.
#[cfg(windows)]
fn runs(dir: &Scratch) -> usize {
    fs::read_to_string(dir.join("runs.txt"))
        .unwrap_or_default()
        .lines()
        .count()
}

#[cfg(windows)]
#[test]
fn s13_5_a_failing_nvidia_smi_adds_nothing() {
    let dir = Scratch::new("nvidia-smi-fails");
    let places = stand_in(&dir, "echo 8.6\r\nexit /b 3");
    assert_eq!(nvidia_cards(&places, LIMITS.nvidia), (Vec::new(), None));
    // No card, so the CUDA version is not asked for.
    assert_eq!(runs(&dir), 1);
}

#[cfg(windows)]
#[test]
fn s13_5_s12_3_nvidia_smi_exit_code_6_is_an_empty_answer() {
    let dir = Scratch::new("nvidia-smi-none");
    let places = stand_in(&dir, "echo No devices were found\r\nexit /b 6");
    let program = nvidia::program(&places).unwrap();
    assert_eq!(
        nvidia::ask(&program, &nvidia::GENERATIONS, LIMITS.nvidia),
        Some(String::new())
    );
    assert_eq!(nvidia_cards(&places, LIMITS.nvidia), (Vec::new(), None));
    assert_eq!(runs(&dir), 2);
}

#[cfg(windows)]
#[test]
fn s13_5_an_nvidia_smi_that_runs_too_long_adds_nothing() {
    let dir = Scratch::new("nvidia-smi-slow");
    // It never ends; cmd's own loop, so stopping it leaves nothing behind.
    let places = stand_in(&dir, ":loop\r\ngoto loop");
    // Long enough for cmd.exe to start on a busy computer (KNOWN-PROBLEMS.md,
    // 2026-11-23: 500 ms stopped it before it wrote its run).
    let limit = Duration::from_secs(2);
    let margin = Duration::from_secs(2);
    let started = Instant::now();
    assert_eq!(nvidia_cards(&places, limit), (Vec::new(), None));
    let took = started.elapsed();
    assert!(took < limit + nvidia::OUTPUT_GRACE + margin, "{took:?}");
    // Asked once: no card, so the CUDA version is not asked for.
    assert_eq!(runs(&dir), 1);

    // The cards answer, but the CUDA version question runs too long: the
    // cards are kept, without a version.
    let dir = Scratch::new("nvidia-smi-slow-version");
    let places = stand_in(
        &dir,
        "if \"%~1\"==\"\" goto loop\r\necho 8.6\r\nexit /b 0\r\n:loop\r\ngoto loop",
    );
    let started = Instant::now();
    assert_eq!(nvidia_cards(&places, limit), (vec!["8.6".to_owned()], None));
    // The cards' answer came within its limit, then the version's ran out.
    let took = started.elapsed();
    assert!(took < limit * 2 + nvidia::OUTPUT_GRACE + margin, "{took:?}");
    assert_eq!(runs(&dir), 2);
}

#[cfg(windows)]
#[test]
fn s13_5_an_nvidia_smi_that_runs_too_long_is_stopped_with_what_it_started() {
    // KNOWN-PROBLEMS.md, 2026-11-23: the stand-in starts a `PING` that
    // holds the output pipes (and its own `ping.txt`) open for 20 s, then
    // never ends. Stopping only `cmd.exe` left the `PING` running.
    let dir = Scratch::new("nvidia-smi-tree");
    let places = stand_in(
        &dir,
        "start /b \"\" PING.EXE -n 20 127.0.0.1 >\"%~dp0ping.txt\"\r\n:loop\r\ngoto loop",
    );
    let limit = Duration::from_secs(3);
    let started = Instant::now();
    assert_eq!(nvidia_cards(&places, limit), (Vec::new(), None));
    let took = started.elapsed();
    assert!(
        took < limit + nvidia::OUTPUT_GRACE + Duration::from_secs(2),
        "{took:?}"
    );
    assert_eq!(runs(&dir), 1);
    let ping = dir.join("ping.txt");
    assert!(ping.is_file(), "the stand-in did not get to start its PING");
    // The PING ended with the stand-in, so its file is free at once.
    let freed = (0..20).any(|_| {
        let removed = fs::remove_file(&ping).is_ok();
        if !removed {
            std::thread::sleep(Duration::from_millis(50));
        }
        removed
    });
    assert!(freed, "the PING the stand-in started is still running");
}

#[test]
fn s13_5_s12_3_the_tools_come_from_the_environment() {
    let tools = Tools::from_env(|name| match name {
        "RUNVIL_NVIDIA_SMI" => Some(OsString::from("C:/fake/nvidia-smi.exe")),
        "PATH" => Some(OsString::from("C:/bin")),
        "ProgramFiles" => Some(OsString::new()),
        "SystemRoot" => Some(OsString::from("C:/Windows")),
        _ => None,
    });
    assert_eq!(
        tools.nvidia.variable.as_deref(),
        Some(std::ffi::OsStr::new("C:/fake/nvidia-smi.exe"))
    );
    assert_eq!(tools.nvidia.program_files, None);
    assert_eq!(tools.path.as_deref(), Some(std::ffi::OsStr::new("C:/bin")));
    assert_eq!(
        tools.nvidia.system_root.as_deref(),
        Some(std::ffi::OsStr::new("C:/Windows"))
    );
}
