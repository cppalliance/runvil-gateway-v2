use super::*;
use serde_json::Value;
use serde_json::json;
fn configured(text: &str) -> (u32, u32, String, String) {
    let mut default_count = 10;
    let mut max_count = 20;
    let mut default_freshness = String::new();
    let mut default_safesearch = String::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim().trim_matches('"'));
            match k {
                "default_count" => default_count = v.parse().unwrap(),
                "max_count" => max_count = v.parse().unwrap(),
                "default_freshness" => default_freshness = v.to_owned(),
                "default_safesearch" => default_safesearch = v.to_owned(),
                _ => {}
            }
        }
    }
    (
        default_count,
        max_count,
        default_freshness,
        default_safesearch,
    )
}

/// The refusal of `body`'s checks (step 1).
fn refusal(body: &Value) -> String {
    match Asked::checked(body) {
        Err(error) => error.to_string(),
        Ok(asked) => panic!("{body} passed: {asked:?}"),
    }
}

/// `body` with the defaults of `section` (steps 1 and 2).
fn search(body: &Value, section: &str) -> PreparedSearch {
    let (dc, mc, df, ds) = configured(section);
    PreparedSearch::parse(body, dc, mc, &df, &ds).unwrap()
}

#[test]
fn s23_9_c6_2_every_refusal_starts_web_search() {
    let bodies = [
        json!("query"),
        json!([]),
        json!({}),
        json!({"query": "   "}),
        json!({"query": "x", "colour": "red"}),
        json!({"query": "x", "count": "3"}),
        json!({"query": "x", "freshness": "week"}),
        json!({"query": "x", "safesearch": "on"}),
        json!({"query": "x", "country": "usa"}),
        json!({"query": "x", "search_lang": "e"}),
        json!({"query": "x", "include_domains": ["https://a.com"]}),
        json!({"query": "x", "exclude_domains": "a.com"}),
    ];
    for body in bodies {
        let message = refusal(&body);
        assert!(message.starts_with("web_search: "), "{body}: {message}");
    }
}

#[test]
fn s23_9_the_body_must_be_a_json_object() {
    assert_eq!(
        refusal(&json!(["query"])),
        "web_search: the body must be a JSON object"
    );
}

#[test]
fn s23_9_fields_not_listed_in_c6_1_are_refused() {
    assert_eq!(
        refusal(&json!({"query": "x", "page": 2})),
        "web_search: unknown field \"page\""
    );
    // Every listed field is accepted.
    let all = json!({"query": "x", "count": 3, "freshness": "pd", "country": "us",
                     "search_lang": "en", "safesearch": "off",
                     "include_domains": ["a.com"], "exclude_domains": ["b.org"]});
    assert!(Asked::checked(&all).is_ok());
}

#[test]
fn s23_9_c6_2_the_query_is_trimmed_and_1_to_512_characters() {
    assert_eq!(refusal(&json!({})), "web_search: query is required");
    assert_eq!(
        refusal(&json!({"query": 5})),
        "web_search: query must be text"
    );
    for empty in ["", "   ", "\t\n "] {
        assert_eq!(
            refusal(&json!({"query": empty})),
            "web_search: query is empty"
        );
    }
    let asked = Asked::checked(&json!({"query": "  rust news \n"})).unwrap();
    assert_eq!(asked.query, "rust news");
    // Characters, not bytes; counted after trimming.
    let longest = "é".repeat(512);
    let padded = format!("  {longest}  ");
    assert_eq!(
        Asked::checked(&json!({ "query": padded })).unwrap().query,
        longest
    );
    assert_eq!(
        refusal(&json!({ "query": "é".repeat(513) })),
        "web_search: query is longer than 512 characters"
    );
}

#[test]
fn s23_9_freshness_as_in_s23_8() {
    for good in ["pd", "pw", "pm", "py", "2024-12-01to2024-12-31"] {
        let asked = Asked::checked(&json!({"query": "x", "freshness": good})).unwrap();
        assert_eq!(asked.freshness.as_deref(), Some(good));
    }
    assert_eq!(
        refusal(&json!({"query": "x", "freshness": "week"})),
        "web_search: freshness \"week\" is not one of pd, pw, pm, py or a date range"
    );
    assert_eq!(
        refusal(&json!({"query": "x", "freshness": 7})),
        "web_search: freshness must be text"
    );
}

#[test]
fn s23_9_safesearch_is_off_moderate_or_strict() {
    for good in ["off", "moderate", "strict"] {
        let asked = Asked::checked(&json!({"query": "x", "safesearch": good})).unwrap();
        assert_eq!(asked.safesearch.as_deref(), Some(good));
    }
    for bad in ["", "on", "Strict"] {
        assert_eq!(
            refusal(&json!({"query": "x", "safesearch": bad})),
            format!("web_search: safesearch \"{bad}\" is not off, moderate or strict")
        );
    }
}

#[test]
fn s23_9_country_is_two_letters_and_search_lang_two_or_three() {
    for good in ["us", "DE", "gB"] {
        let asked = Asked::checked(&json!({"query": "x", "country": good})).unwrap();
        assert_eq!(asked.country.as_deref(), Some(good));
    }
    for bad in ["", "u", "usa", "u1", "é1", " us"] {
        assert_eq!(
            refusal(&json!({"query": "x", "country": bad})),
            format!("web_search: country \"{bad}\" is not two letters")
        );
    }
    for good in ["en", "jpn", "FR"] {
        let asked = Asked::checked(&json!({"query": "x", "search_lang": good})).unwrap();
        assert_eq!(asked.search_lang.as_deref(), Some(good));
    }
    for bad in ["", "e", "engl", "pt-br", "e1"] {
        assert_eq!(
            refusal(&json!({"query": "x", "search_lang": bad})),
            format!("web_search: search_lang \"{bad}\" is not two or three letters")
        );
    }
}

#[test]
fn s23_9_each_domain_is_a_bare_valid_domain_name() {
    let label = "a".repeat(63);
    let longest = format!("{label}.{label}.{label}.{}", "b".repeat(61));
    assert_eq!(longest.len(), 253);
    let good = json!([
        "example.com",
        "News.BBC.co.uk",
        "a-b.c0",
        "xn--d1acj3b.xn--p1ai",
        longest
    ]);
    let asked = Asked::checked(&json!({"query": "x", "include_domains": good,
                                       "exclude_domains": ["ads.example.com"]}))
    .unwrap();
    assert_eq!(asked.include_domains.len(), 5);
    // Compared without case later (decision 491): kept in lower case.
    assert_eq!(asked.include_domains[1], "news.bbc.co.uk");
    assert_eq!(asked.exclude_domains, ["ads.example.com"]);
    let too_long_label = format!("{}.com", "a".repeat(64));
    let too_long = format!("{longest}.b");
    for bad in [
        "",
        "com",
        "https://a.com",
        "a.com/path",
        "a.com:443",
        "a.com.",
        ".a.com",
        "a..com",
        "-a.com",
        "a-.com",
        "a_b.com",
        "a.com ",
        "é.com",
        too_long_label.as_str(),
        too_long.as_str(),
    ] {
        for field in ["include_domains", "exclude_domains"] {
            let message = refusal(&json!({"query": "x", field: ["ok.com", bad]}));
            assert!(
                message.starts_with(&format!("web_search: {field} item ")),
                "{bad}: {message}"
            );
            assert!(
                message.ends_with(" is not a bare domain name"),
                "{bad}: {message}"
            );
        }
    }
    for not_a_list in [json!("a.com"), json!(3), json!({"a": "b"})] {
        assert_eq!(
            refusal(&json!({"query": "x", "include_domains": not_a_list})),
            "web_search: include_domains must be a list of domain names"
        );
    }
    assert_eq!(
        refusal(&json!({"query": "x", "exclude_domains": [7]})),
        "web_search: exclude_domains item 7 is not a bare domain name"
    );
}

#[test]
fn s23_9_a_refused_value_is_quoted_short() {
    let long = "w".repeat(5_000);
    let message = refusal(&json!({"query": "x", "freshness": long}));
    assert!(message.chars().count() < 200, "{message}");
    assert!(message.contains('…'), "{message}");
}

#[test]
fn s23_9_a_field_sent_as_null_counts_as_left_out() {
    let body = json!({"query": "x", "count": null, "freshness": null, "country": null,
                      "search_lang": null, "safesearch": null,
                      "include_domains": null, "exclude_domains": null});
    let search = search(
        &body,
        "default_count = 4\ndefault_safesearch = \"moderate\"\n",
    );
    assert_eq!(search.count, 4);
    assert_eq!(search.safesearch.as_deref(), Some("moderate"));
    assert_eq!(
        (search.freshness, search.country, search.search_lang),
        (None, None, None)
    );
    assert!(search.include_domains.is_empty() && search.exclude_domains.is_empty());
    assert_eq!(
        refusal(&json!({"query": null})),
        "web_search: query is required"
    );
}

#[test]
fn s23_9_count_defaults_and_is_held_to_1_to_max_count() {
    let section = "default_count = 7\nmax_count = 12\n";
    let count = |body: Value| search(&body, section).count;
    assert_eq!(count(json!({"query": "x"})), 7);
    assert_eq!(count(json!({"query": "x", "count": 3})), 3);
    assert_eq!(count(json!({"query": "x", "count": 12})), 12);
    assert_eq!(count(json!({"query": "x", "count": 13})), 12);
    assert_eq!(count(json!({"query": "x", "count": u64::MAX})), 12);
    assert_eq!(count(json!({"query": "x", "count": 1e300})), 12);
    // Decision 492: the whole part, so 0 and negatives give 1.
    assert_eq!(count(json!({"query": "x", "count": 0})), 1);
    assert_eq!(count(json!({"query": "x", "count": -5})), 1);
    assert_eq!(count(json!({"query": "x", "count": i64::MIN})), 1);
    assert_eq!(count(json!({"query": "x", "count": 0.9})), 1);
    assert_eq!(count(json!({"query": "x", "count": 5.7})), 5);
    // The settings' own defaults: 10 of at most 20.
    assert_eq!(search(&json!({"query": "x"}), "").count, 10);
    assert_eq!(search(&json!({"query": "x", "count": 50}), "").count, 20);
}

#[test]
fn s23_9_count_must_be_a_number() {
    for bad in [json!("3"), json!(true), json!([3]), json!({"n": 3})] {
        assert_eq!(
            refusal(&json!({"query": "x", "count": bad})),
            "web_search: count must be a number"
        );
    }
}

#[test]
fn s23_9_freshness_and_safesearch_left_out_take_the_configured_defaults() {
    // `""` configured: none.
    let none = search(&json!({"query": "x"}), "");
    assert_eq!((none.freshness, none.safesearch), (None, None));
    let section = "default_freshness = \"pw\"\ndefault_safesearch = \"strict\"\n";
    let defaults = search(&json!({"query": "x"}), section);
    assert_eq!(defaults.freshness.as_deref(), Some("pw"));
    assert_eq!(defaults.safesearch.as_deref(), Some("strict"));
    // Given ones win.
    let given = search(
        &json!({"query": "x", "freshness": "pd", "safesearch": "off"}),
        section,
    );
    assert_eq!(given.freshness.as_deref(), Some("pd"));
    assert_eq!(given.safesearch.as_deref(), Some("off"));
    // S-23.8's `""`, sent: no freshness for this search.
    let empty = search(&json!({"query": "x", "freshness": ""}), section);
    assert_eq!(empty.freshness, None);
}

#[test]
fn s23_9_the_search_keeps_the_query_and_the_other_options() {
    let search = search(
        &json!({"query": "  q  ", "country": "us", "search_lang": "en",
               "include_domains": ["A.com"], "exclude_domains": ["b.com"]}),
        "",
    );
    assert_eq!(search.query, "q");
    assert_eq!(search.country.as_deref(), Some("us"));
    assert_eq!(search.search_lang.as_deref(), Some("en"));
    assert_eq!(search.include_domains, ["a.com"]);
    assert_eq!(search.exclude_domains, ["b.com"]);
}
