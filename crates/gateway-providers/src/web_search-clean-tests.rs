use super::*;
use serde_json::Value;
use serde_json::json;
/// `(strip_tracking, max_per_host)` parsed from test section snippet `text`.
fn configured(text: &str) -> (bool, u32) {
    let strip_tracking = !text.contains("strip_tracking = false");
    let max_per_host = if text.contains("max_per_host = 1") {
        1
    } else {
        2
    };
    (strip_tracking, max_per_host)
}

/// A search for "rust" keeping up to `count` results.
fn asked(count: u32) -> PreparedSearch {
    PreparedSearch {
        query: "rust".to_owned(),
        count,
        freshness: None,
        safesearch: None,
        country: None,
        search_lang: None,
        include_domains: Vec::new(),
        exclude_domains: Vec::new(),
    }
}

/// The reply, as JSON, for `found` with `search` and the section `text`.
fn replied(search: &PreparedSearch, text: &str, found: Vec<RawSearchHit>) -> Value {
    {
        let (strip, per_host) = configured(text);
        serde_json::to_value(build_reply(search, strip, per_host, found)).unwrap()
    }
}

/// The links of `found` that the reply keeps, with the section `text`.
fn kept(search: &PreparedSearch, text: &str, found: &[&str]) -> Vec<String> {
    let found = found.iter().map(|url| RawSearchHit::at(url)).collect();
    replied(search, text, found)["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| result["url"].as_str().unwrap().to_owned())
        .collect()
}

/// A result with every field given.
fn full() -> RawSearchHit {
    RawSearchHit {
        url: "https://www.rust-lang.org/learn?x=1".to_owned(),
        title: Some("<strong>Learn</strong>  Rust".to_owned()),
        description: Some("A &amp; B\n<em>C</em>".to_owned()),
        age: Some(" 2 days ago ".to_owned()),
        site_name: Some("Rust &amp; Co".to_owned()),
        extra_snippets: vec!["one".to_owned(), "<b>two</b>".to_owned()],
    }
}

#[test]
fn c6_1_the_reply_has_the_query_and_its_results_in_order() {
    let reply = replied(&asked(10), "", vec![full()]);
    assert_eq!(
        reply,
        json!({"query": "rust", "results": [{
            "title": "Learn Rust",
            "url": "https://www.rust-lang.org/learn?x=1",
            "description": "A & B C",
            "age": "2 days ago",
            "site_name": "Rust & Co",
            "extra_snippets": ["one", "two"],
        }]})
    );
    let keys: Vec<&String> = reply["results"][0].as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "title",
            "url",
            "description",
            "age",
            "site_name",
            "extra_snippets"
        ]
    );
}

#[test]
fn c6_1_title_description_and_extra_snippets_are_always_there() {
    let reply = replied(&asked(10), "", vec![RawSearchHit::at("https://a.com/")]);
    assert_eq!(reply["results"][0]["title"], "");
    assert_eq!(reply["results"][0]["description"], "");
    assert_eq!(reply["results"][0]["extra_snippets"], json!([]));
}

#[test]
fn c6_1_age_only_when_there_is_one() {
    let mut found = full();
    found.age = None;
    let mut blank = full();
    blank.age = Some(" <b></b> ".to_owned());
    let reply = replied(&asked(10), "", vec![found, blank]);
    for result in reply["results"].as_array().unwrap() {
        assert!(result.get("age").is_none(), "{result}");
    }
}

#[test]
fn c6_1_no_results_is_an_empty_list() {
    assert_eq!(
        replied(&asked(10), "", Vec::new()),
        json!({"query": "rust", "results": []})
    );
}

#[test]
fn s23_9_step_4_text_is_cut_to_its_lengths() {
    let found = RawSearchHit {
        url: "https://a.com/".to_owned(),
        title: Some("t".repeat(600)),
        description: Some("d".repeat(5000)),
        age: Some("a".repeat(100)),
        site_name: None,
        extra_snippets: (0..10)
            .map(|n| format!("{n}{}", "s".repeat(2000)))
            .collect(),
    };
    let reply = replied(&asked(10), "", vec![found]);
    let result = &reply["results"][0];
    let length = |value: &Value| value.as_str().unwrap().chars().count();
    assert_eq!(length(&result["title"]), 512);
    assert_eq!(length(&result["description"]), 4096);
    assert_eq!(length(&result["age"]), 64);
    let snippets = result["extra_snippets"].as_array().unwrap();
    assert_eq!(snippets.len(), 8);
    assert!(snippets.iter().all(|snippet| length(snippet) == 1024));
    assert!(snippets[7].as_str().unwrap().starts_with('7'));
}

#[test]
fn s23_9_step_4_tracking_parameters_are_removed() {
    let found = [
        "https://a.com/p?utm_source=x&id=7&fbclid=1&gclid=2&mc_cid=3&mc_eid=4&utm_=5#top",
        "https://b.com/?utm_medium=y",
        "https://c.com/?keep=utm_source",
    ];
    assert_eq!(
        kept(&asked(10), "", &found),
        [
            "https://a.com/p?id=7#top",
            "https://b.com/",
            "https://c.com/?keep=utm_source"
        ]
    );
}

#[test]
fn s23_9_step_4_tracking_parameters_stay_without_strip_tracking() {
    let found = ["https://a.com/?utm_source=x&id=7"];
    assert_eq!(
        kept(&asked(10), "strip_tracking = false\n", &found),
        ["https://a.com/?utm_source=x&id=7"]
    );
}

#[test]
fn s23_9_step_4_site_name_is_the_providers_else_the_host() {
    // Decision 495.
    let mut without = full();
    without.site_name = None;
    let mut blank = full();
    blank.site_name = Some("  ".to_owned());
    blank.url = "https://Docs.RS/x".to_owned();
    let reply = replied(&asked(10), "", vec![full(), without, blank]);
    let names: Vec<&Value> = reply["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|result| &result["site_name"])
        .collect();
    assert_eq!(names, ["Rust & Co", "www.rust-lang.org", "docs.rs"]);
}

#[test]
fn s23_9_step_4_links_that_are_not_http_or_https_are_dropped() {
    let found = [
        "ftp://a.com/file",
        "javascript:alert(1)",
        "mailto:x@a.com",
        "not a link",
        "",
        "//a.com/",
        "http://kept.com/",
        "HTTPS://kept.org/",
    ];
    assert_eq!(
        kept(&asked(10), "", &found),
        ["http://kept.com/", "HTTPS://kept.org/"]
    );
}

#[test]
fn s23_9_step_4_links_longer_than_2048_characters_are_dropped() {
    let at_limit = format!("https://a.com/{}", "x".repeat(2048 - 14));
    let over = format!("https://b.com/{}", "x".repeat(2049 - 14));
    assert_eq!(at_limit.chars().count(), 2048);
    assert_eq!(kept(&asked(10), "", &[&at_limit, &over]), [at_limit]);
}

#[test]
fn s23_9_step_4_the_length_is_checked_after_tracking_is_removed() {
    let long = format!("https://a.com/?utm_source={}", "x".repeat(2048));
    assert_eq!(kept(&asked(10), "", &[&long]), ["https://a.com/"]);
}

#[test]
fn s23_9_step_4_include_domains_keeps_the_domain_and_its_subdomains() {
    let mut search = asked(10);
    search.include_domains = vec!["rust-lang.org".to_owned()];
    let found = [
        "https://rust-lang.org/",
        "https://doc.RUST-LANG.org/book",
        "https://notrust-lang.org/",
        "https://rust-lang.org.evil.com/",
        "https://docs.rs/",
    ];
    assert_eq!(
        kept(&search, "", &found),
        ["https://rust-lang.org/", "https://doc.RUST-LANG.org/book"]
    );
}

#[test]
fn s23_9_step_4_exclude_domains_drops_the_domain_and_its_subdomains() {
    let mut search = asked(10);
    search.exclude_domains = vec!["pinterest.com".to_owned(), "spam.net".to_owned()];
    let found = [
        "https://www.pinterest.com/pin",
        "https://pinterest.com/",
        "https://a.spam.net/",
        "https://mypinterest.com/",
        "https://docs.rs/",
    ];
    assert_eq!(
        kept(&search, "", &found),
        ["https://mypinterest.com/", "https://docs.rs/"]
    );
}

#[test]
fn s23_9_step_4_at_most_max_per_host_per_site() {
    // Decision 496: per host, compared without case.
    let found = [
        "https://a.com/1",
        "https://A.com/2",
        "https://a.com/3",
        "https://www.a.com/4",
        "https://b.com/5",
    ];
    assert_eq!(
        kept(&asked(10), "", &found),
        [
            "https://a.com/1",
            "https://A.com/2",
            "https://www.a.com/4",
            "https://b.com/5"
        ]
    );
    assert_eq!(
        kept(&asked(10), "max_per_host = 1\n", &found),
        ["https://a.com/1", "https://www.a.com/4", "https://b.com/5"]
    );
}

#[test]
fn s23_9_step_4_up_to_count_results() {
    let found = [
        "https://a.com/",
        "https://b.com/",
        "https://c.com/",
        "https://d.com/",
    ];
    assert_eq!(
        kept(&asked(2), "", &found),
        ["https://a.com/", "https://b.com/"]
    );
}

#[test]
fn s23_9_step_4_dropped_results_do_not_use_up_the_count() {
    // The filters come before the count, so later results fill in.
    let mut search = asked(2);
    search.exclude_domains = vec!["b.com".to_owned()];
    let found = [
        "ftp://x.com/",
        "https://a.com/1",
        "https://a.com/2",
        "https://a.com/3",
        "https://b.com/",
        "https://c.com/",
    ];
    assert_eq!(
        kept(&search, "max_per_host = 1\n", &found),
        ["https://a.com/1", "https://c.com/"]
    );
}

#[test]
fn s23_9_step_4_the_link_is_trimmed() {
    assert_eq!(
        kept(&asked(10), "", &["  https://a.com/x \n"]),
        ["https://a.com/x"]
    );
}

#[test]
fn s23_9_step_4_a_trailing_dot_on_the_host_is_the_same_site() {
    // The 16.26 review: `example.com.` is `example.com`.
    let mut excluded = asked(10);
    excluded.exclude_domains = vec!["example.com".to_owned()];
    assert_eq!(
        kept(
            &excluded,
            "",
            &["https://example.com./", "https://www.example.com./x"]
        ),
        Vec::<String>::new()
    );
    let mut included = asked(10);
    included.include_domains = vec!["example.com".to_owned()];
    assert_eq!(
        kept(&included, "", &["https://example.com./"]),
        ["https://example.com./"]
    );
    assert_eq!(
        kept(
            &asked(10),
            "max_per_host = 1\n",
            &["https://example.com/1", "https://example.com./2"]
        ),
        ["https://example.com/1"]
    );
    let reply = replied(
        &asked(10),
        "",
        vec![RawSearchHit::at("https://Example.com./")],
    );
    assert_eq!(reply["results"][0]["site_name"], "example.com");
}

#[test]
fn s23_9_step_4_the_host_is_the_links_real_host() {
    // User information before `@` is not the host, and a port is not part
    // of it.
    let mut excluded = asked(10);
    excluded.exclude_domains = vec!["evil.com".to_owned()];
    assert_eq!(
        kept(
            &excluded,
            "",
            &["https://example.com@evil.com/", "https://evil.com:8443/"]
        ),
        Vec::<String>::new()
    );
    let mut included = asked(10);
    included.include_domains = vec!["example.com".to_owned()];
    assert_eq!(
        kept(
            &included,
            "",
            &[
                "https://example.com@evil.com/",
                "https://example.com:8443/x"
            ]
        ),
        ["https://example.com:8443/x"]
    );
    assert_eq!(
        kept(
            &asked(10),
            "max_per_host = 1\n",
            &["https://a.com:1/", "https://a.com:2/"]
        ),
        ["https://a.com:1/"]
    );
}

#[test]
fn s23_9_step_4_every_trailing_dot_on_the_host_is_dropped() {
    let mut excluded = asked(10);
    excluded.exclude_domains = vec!["example.com".to_owned()];
    assert_eq!(
        kept(
            &excluded,
            "",
            &["https://example.com../", "https://a.example.com.../"]
        ),
        Vec::<String>::new()
    );
    let reply = replied(
        &asked(10),
        "",
        vec![RawSearchHit::at("https://Example.com../")],
    );
    assert_eq!(reply["results"][0]["site_name"], "example.com");
}

#[test]
fn s23_9_step_4_a_host_of_only_dots_matches_no_domain_and_has_no_site_name() {
    let reply = replied(
        &asked(10),
        "",
        vec![
            RawSearchHit::at("https://./"),
            RawSearchHit::at("http://../x"),
        ],
    );
    for result in reply["results"].as_array().unwrap() {
        assert!(result.get("site_name").is_none(), "{result}");
    }
    let mut included = asked(10);
    included.include_domains = vec!["example.com".to_owned()];
    assert_eq!(kept(&included, "", &["https://./"]), Vec::<String>::new());
    let mut excluded = asked(10);
    excluded.exclude_domains = vec!["example.com".to_owned()];
    assert_eq!(kept(&excluded, "", &["https://./"]), ["https://./"]);
}
