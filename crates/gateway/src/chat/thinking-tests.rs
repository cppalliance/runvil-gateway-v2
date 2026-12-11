use super::Asked;
use super::fit;
use super::kwargs;
use crate::llama::template_check::Kind;
use crate::llama::template_check::Template;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn asked(value: Value) -> Asked {
    Asked::read(&object(value))
}

fn template(kind: Kind, levels: &[&str], keeps_thinking: bool) -> Template {
    Template {
        kind,
        levels: levels.iter().map(|level| (*level).to_owned()).collect(),
        keeps_thinking,
        takes_tools: false,
        text: String::new(),
    }
}

fn sent(request: Value, template: Option<&Template>) -> Option<Value> {
    kwargs(&object(request), template)
}

#[test]
fn s6_13_on_or_off_comes_from_enable_thinking_then_thinking_type() {
    assert_eq!(
        asked(json!({"chat_template_kwargs": {"enable_thinking": false}, "thinking": {"type": "enabled"}})).said,
        Some(false)
    );
    assert_eq!(
        asked(json!({"chat_template_kwargs": {"enable_thinking": "yes"}, "thinking": {"type": "enabled", "budget_tokens": 9}})).said,
        Some(true)
    );
    assert_eq!(
        asked(json!({"thinking": {"type": "disabled"}})).said,
        Some(false)
    );
    // Top-level enable_thinking is not read.
    assert_eq!(asked(json!({"enable_thinking": true})), Asked::default());
}

#[test]
fn s6_13_the_effort_and_how_it_meets_on_or_off() {
    let effort = |value: Value| asked(value).effort;
    assert_eq!(
        effort(
            json!({"reasoning_effort": "high", "chat_template_kwargs": {"reasoning_effort": "low"}})
        ),
        Some("high".to_owned())
    );
    assert_eq!(
        effort(json!({"chat_template_kwargs": {"reasoning_effort": "low"}})),
        Some("low".to_owned())
    );
    assert_eq!(
        effort(json!({"chat_template_kwargs": {"reasoning_effort": "huge"}})),
        None
    );
    // An effort alone switches thinking on, unless it is none.
    assert_eq!(asked(json!({"reasoning_effort": "low"})).on(), Some(true));
    assert_eq!(asked(json!({"reasoning_effort": "none"})).on(), Some(false));
    // On or off wins and a disagreeing effort is dropped.
    let off_high = asked(
        json!({"chat_template_kwargs": {"enable_thinking": false}, "reasoning_effort": "high"}),
    );
    assert_eq!((off_high.on(), off_high.effort), (Some(false), None));
    let on_none = asked(
        json!({"chat_template_kwargs": {"enable_thinking": true}, "reasoning_effort": "none"}),
    );
    assert_eq!((on_none.on(), on_none.effort), (Some(true), None));
    assert_eq!(
        asked(json!({"chat_template_kwargs": {"preserve_thinking": true}})).preserve,
        Some(true)
    );
}

#[test]
fn s6_15_on_off_only_gets_enable_thinking_and_keeps_the_other_keys_in_order() {
    let qwen3 = template(Kind::OnOffOnly, &[], false);
    let request = json!({"chat_template_kwargs": {"a": 1, "enable_thinking": false, "reasoning_effort": "low", "z": 2}});
    let out = sent(request, Some(&qwen3)).unwrap();
    assert_eq!(
        serde_json::to_string(&out).unwrap(),
        r#"{"a":1,"z":2,"enable_thinking":false}"#
    );
    // An effort decides it.
    assert_eq!(
        sent(json!({"reasoning_effort": "medium"}), Some(&qwen3)),
        Some(json!({"enable_thinking": true}))
    );
    // Nothing asked, nothing sent.
    assert_eq!(sent(json!({}), Some(&qwen3)), None);
    assert_eq!(
        sent(json!({"chat_template_kwargs": {}}), Some(&qwen3)),
        Some(json!({}))
    );
}

#[test]
fn s6_15_on_off_and_effort_fits_the_effort_to_the_levels() {
    let both = template(Kind::OnOffAndEffort, &["low", "medium", "high"], false);
    assert_eq!(
        sent(json!({"reasoning_effort": "medium"}), Some(&both)),
        Some(json!({"enable_thinking": true, "reasoning_effort": "medium"}))
    );
    assert_eq!(
        sent(json!({"reasoning_effort": "xhigh"}), Some(&both)),
        Some(json!({"enable_thinking": true, "reasoning_effort": "high"}))
    );
    assert_eq!(
        sent(json!({"reasoning_effort": "none"}), Some(&both)),
        Some(json!({"enable_thinking": false}))
    );
    assert_eq!(
        sent(
            json!({"chat_template_kwargs": {"enable_thinking": false}}),
            Some(&both)
        ),
        Some(json!({"enable_thinking": false}))
    );
    assert_eq!(
        sent(json!({"thinking": {"type": "enabled"}}), Some(&both)),
        Some(json!({"enable_thinking": true}))
    );
    assert_eq!(sent(json!({}), Some(&both)), None);
}

#[test]
fn s6_15_fitting_an_effort() {
    let levels = |list: &[&str]| -> Vec<String> { list.iter().map(|l| (*l).to_owned()).collect() };
    assert_eq!(fit("high", &levels(&["low", "high"])), "high");
    assert_eq!(fit("xhigh", &levels(&["low", "max"])), "max");
    assert_eq!(fit("xhigh", &levels(&["low", "medium"])), "medium");
    assert_eq!(fit("max", &levels(&["low", "high", "xhigh"])), "xhigh");
    // Nothing below: the weakest offered level.
    assert_eq!(fit("minimal", &levels(&["medium", "high"])), "medium");
    assert_eq!(fit("low", &levels(&["high", "medium"])), "medium");
}

#[test]
fn s6_15_effort_only_gets_reasoning_effort() {
    let effort = template(Kind::EffortOnly, &["low", "medium", "high"], false);
    let with_none = template(Kind::EffortOnly, &["none", "low", "high"], false);
    let effort_of = |request: Value, template: &Template| {
        sent(request, Some(template)).map(|kwargs| kwargs["reasoning_effort"].clone())
    };
    // The Harness client's switch (C-4.1).
    assert_eq!(
        effort_of(
            json!({"chat_template_kwargs": {"enable_thinking": false}}),
            &effort
        ),
        Some(json!("low"))
    );
    assert_eq!(
        effort_of(
            json!({"chat_template_kwargs": {"enable_thinking": false}}),
            &with_none
        ),
        Some(json!("none"))
    );
    assert_eq!(
        effort_of(
            json!({"chat_template_kwargs": {"enable_thinking": true}}),
            &effort
        ),
        Some(json!("high"))
    );
    assert_eq!(
        effort_of(json!({"reasoning_effort": "minimal"}), &effort),
        Some(json!("low"))
    );
    assert_eq!(
        effort_of(json!({"reasoning_effort": "medium"}), &with_none),
        Some(json!("medium"))
    );
    assert_eq!(
        effort_of(json!({"reasoning_effort": "max"}), &effort),
        Some(json!("high"))
    );
    assert_eq!(
        effort_of(json!({"reasoning_effort": "none"}), &effort),
        Some(json!("none"))
    );
    let allows_max = template(Kind::EffortOnly, &["low", "max"], false);
    assert_eq!(
        effort_of(json!({"reasoning_effort": "max"}), &allows_max),
        Some(json!("max"))
    );
    assert_eq!(sent(json!({}), Some(&effort)), None);
}

#[test]
fn s6_15_templates_that_cannot_switch_get_nothing_and_unknown_ones_get_on_or_off() {
    for kind in [Kind::AlwaysThinks, Kind::CannotThink] {
        let template = template(kind, &[], false);
        assert_eq!(
            sent(
                json!({"chat_template_kwargs": {"enable_thinking": true}, "reasoning_effort": "low"}),
                Some(&template)
            ),
            Some(json!({})),
            "{kind:?}"
        );
        assert_eq!(
            sent(json!({"reasoning_effort": "low"}), Some(&template)),
            None
        );
    }
    assert_eq!(
        sent(json!({"thinking": {"type": "disabled"}}), None),
        Some(json!({"enable_thinking": false}))
    );
    // An effort alone does not say on or off to an unknown template.
    assert_eq!(sent(json!({"reasoning_effort": "low"}), None), None);
}

#[test]
fn s6_15_preserve_thinking_goes_only_to_templates_that_keep_it() {
    let keeps = template(Kind::OnOffOnly, &[], true);
    let request = json!({"chat_template_kwargs": {"preserve_thinking": false}});
    assert_eq!(
        sent(request.clone(), Some(&keeps)),
        Some(json!({"preserve_thinking": false}))
    );
    let forgets = template(Kind::OnOffOnly, &[], false);
    assert_eq!(sent(request, Some(&forgets)), Some(json!({})));
}
