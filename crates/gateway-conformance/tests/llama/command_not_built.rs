//! Building llama.cpp from source (S-13.18) is on the "later" list
//! (DECISIONS.md D-138): the install command checked from outside for what
//! the first release does instead.

use std::fs;

use gateway_conformance::Finished;
use gateway_fakes::github::{Asset, GithubConfig, Release};
use gateway_fakes::llama;

use super::super::tests::{DOWNLOADS, configure, installed_in, state, with_github};
use super::{fetched, folder, install, no_working_folders};

#[test]
fn s13_18_no_fitting_build_or_a_failed_try_ends_the_install_and_keeps_the_old_one() {
    // Building from source is on the "later" list (D-138): a computer with
    // no fitting ready-made build gets S-13.7's error, a build that fails
    // its try gets S-13.13's, nothing else is downloaded and the old
    // install stays.
    let (home, server, _) = with_github("s13_18_not_built", |_, _| {});
    let program = installed_in(&home, &folder(&home));
    let before = fs::read(folder(&home).join("runvil-llama.json")).unwrap();
    let tag = "b12600";
    let release = |asset: &str| GithubConfig {
        releases: vec![Release {
            tag_name: tag.to_owned(),
            assets: vec![Asset::new(asset, "build.zip")],
            ..Release::default()
        }],
        ..GithubConfig::default()
    };
    let kept = |finished: &Finished| {
        assert_eq!(finished.status.code(), Some(1), "{}", finished.stdout);
        assert_eq!(
            fs::read(folder(&home).join("runvil-llama.json")).unwrap(),
            before
        );
        assert!(program.is_file());
        no_working_folders(&home);
    };
    // Only another computer's Vulkan build is published.
    let other_os = if cfg!(windows) { "ubuntu" } else { "win" };
    configure(
        &home,
        &release(&format!("llama-{tag}-bin-{other_os}-vulkan-x64.zip")),
    );
    let finished = install(&home, Some(&server), &["--backend", "vulkan"]);
    assert!(
        finished.stdout.contains(&format!(
            "no vulkan build of llama.cpp is published for this computer ({} {}) in release {tag}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
        "{}",
        finished.stdout
    );
    kept(&finished);
    assert!(fetched(&home).is_empty());
    // The fitting build fails its try.
    let asset = llama::asset_name(tag, "vulkan");
    configure(&home, &release(&asset));
    let control = llama::Control {
        version_exit_code: 4,
        ..llama::Control::default()
    };
    llama::write_control(&state(&home), &control).unwrap();
    let finished = install(&home, Some(&server), &["--backend", "vulkan"]);
    assert!(
        finished
            .stdout
            .contains("the new llama-server failed to start (exit code: 4)"),
        "{}",
        finished.stdout
    );
    kept(&finished);
    assert_eq!(fetched(&home), [format!("{DOWNLOADS}{tag}/{asset}")]);
    server.stop().unwrap();
    home.remove().unwrap();
}
