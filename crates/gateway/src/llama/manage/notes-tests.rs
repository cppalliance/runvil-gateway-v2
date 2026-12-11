use super::*;
fn release(number: u32) -> NoteRelease {
    NoteRelease {
        tag_name: format!("b{number}"),
        draft: false,
        body: Some(format!(
            "change {number} [PR](https://github.com/x/y/pull/{number})\nmore"
        )),
    }
}

#[test]
fn s13_29_at_most_50_newest_first_with_total_and_truncated() {
    // Newest first, stopping at the installed release; drafts skipped.
    let mut releases: Vec<NoteRelease> = (1..=60).rev().map(release).collect();
    releases[1].draft = true;
    let listed = changes(&releases, "b5");
    assert_eq!(listed.total_changes, 54);
    assert!(listed.truncated);
    assert_eq!(listed.changes.len(), MAX_CHANGES);
    assert_eq!(listed.changes[0].summary, "change 60 PR");
    assert_eq!(listed.changes[1].summary, "change 58 PR");
    assert_eq!(
        listed.changes[0].links,
        vec![
            Link {
                label: "b60".to_owned(),
                url: "https://github.com/ggml-org/llama.cpp/releases/tag/b60".to_owned(),
            },
            Link {
                label: "PR".to_owned(),
                url: "https://github.com/x/y/pull/60".to_owned(),
            },
        ]
    );
    let few = changes(&releases[50..], "b5");
    assert_eq!((few.total_changes, few.truncated), (5, false));
    assert_eq!(few.changes[4].summary, "change 6 PR");
    // No notes: an empty summary, only the release's page.
    let bare = changes(
        &[NoteRelease {
            tag_name: "b9".to_owned(),
            draft: false,
            body: None,
        }],
        "b1",
    );
    assert_eq!(bare.changes[0].summary, "");
    assert_eq!(bare.changes[0].links.len(), 1);
}

#[test]
fn s13_29_only_build_releases_are_counted() {
    // Decision 197: a `v1.0` or `latest` release is not a change.
    let mut releases: Vec<NoteRelease> = (1..=4).rev().map(release).collect();
    releases[1].tag_name = "v1.0".to_owned();
    releases.insert(
        1,
        NoteRelease {
            tag_name: "latest".to_owned(),
            draft: false,
            body: Some("not a build".to_owned()),
        },
    );
    let listed = changes(&releases, "b1");
    assert_eq!((listed.total_changes, listed.truncated), (2, false));
    let summaries: Vec<&str> = listed
        .changes
        .iter()
        .map(|change| change.summary.as_str())
        .collect();
    assert_eq!(summaries, vec!["change 4 PR", "change 2 PR"]);
}
