//! S-5.7: `system` turns inside an Anthropic request's `messages`.

use super::moved;
use serde_json::Value;
use serde_json::json;
/// `request` after the move.
fn after(request: Value) -> Value {
    let Value::Object(mut object) = request else {
        panic!("not an object");
    };
    moved(&mut object);
    Value::Object(object)
}

fn note(text: &str) -> Value {
    json!({"type": "text", "text": format!("<system-reminder>\n{text}\n</system-reminder>")})
}

#[test]
fn s5_7_a_request_without_system_turns_is_left_as_it_is() {
    let asked =
        json!({"model": "m", "messages": [{"role": "user", "content": "hi"}], "max_tokens": 5});
    assert_eq!(after(asked.clone()), asked);
    let odd = json!({"messages": "not a list", "system": 5});
    assert_eq!(after(odd.clone()), odd);
}

#[test]
fn s5_7_s5_16_turns_before_any_other_go_to_system_which_keeps_its_place() {
    let asked = json!({"model": "m", "system": null, "messages": [
        {"role": "system", "content": "Be brief."},
        {"role": "system", "content": [{"type": "text", "text": "Use English."}]},
        {"role": "user", "content": "hi"}], "max_tokens": 5});
    let got = after(asked);
    assert_eq!(
        got.to_string(),
        json!({"model": "m", "system": [
            {"type": "text", "text": "Be brief."},
            {"type": "text", "text": "Use English."}],
            "messages": [{"role": "user", "content": "hi"}], "max_tokens": 5})
        .to_string()
    );
    // One text with no `system`: a string, added last.
    let got = after(
        json!({"messages": [{"role": "system", "content": "Be brief."},
        {"role": "user", "content": "hi"}]}),
    );
    assert_eq!(
        got.to_string(),
        r#"{"messages":[{"role":"user","content":"hi"}],"system":"Be brief."}"#
    );
    // A string `system` gets the texts after blank lines; a list gets blocks.
    let got = after(json!({"system": "Own.", "messages": [
        {"role": "system", "content": "A"}, {"role": "system", "content": "B"},
        {"role": "user", "content": "hi"}]}));
    assert_eq!(got["system"], "Own.\n\nA\n\nB");
    let got = after(
        json!({"system": [{"type": "text", "text": "Own."}], "messages": [
        {"role": "system", "content": "A"}, {"role": "user", "content": "hi"}]}),
    );
    assert_eq!(
        got["system"],
        json!([{"type": "text", "text": "Own."}, {"type": "text", "text": "A"}])
    );
    // Any other `system` is left unchanged.
    let got = after(json!({"system": 7, "messages": [
        {"role": "system", "content": "A"}, {"role": "user", "content": "hi"}]}));
    assert_eq!(got["system"], 7);
    assert_eq!(got["messages"], json!([{"role": "user", "content": "hi"}]));
}

#[test]
fn s5_7_a_turn_after_a_user_turn_goes_at_its_end_as_a_reminder() {
    let got = after(json!({"messages": [
        {"role": "user", "content": "hi"},
        {"role": "system", "content": "Note one."},
        {"role": "system", "content": "<system-reminder>\nAlready.\n</system-reminder>"},
        {"role": "user", "content": [{"type": "text", "text": "more"}]},
        {"role": "system", "content": "Note two."},
        {"role": "user", "content": ""},
        {"role": "system", "content": "Note three."}]}));
    assert_eq!(
        got,
        json!({"messages": [
            {"role": "user", "content": [{"type": "text", "text": "hi"}, note("Note one."),
                {"type": "text", "text": "<system-reminder>\nAlready.\n</system-reminder>"}]},
            {"role": "user", "content": [{"type": "text", "text": "more"}, note("Note two.")]},
            {"role": "user", "content": [note("Note three.")]}]})
    );
}

#[test]
fn s5_7_a_user_turn_of_only_tool_results_takes_the_note_inside_its_last_result() {
    let got = after(json!({"messages": [
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "a", "content": "first"},
            {"type": "tool_result", "tool_use_id": "b", "content": "second"}]},
        {"role": "system", "content": "Note."}]}));
    assert_eq!(
        got["messages"][0]["content"],
        json!([
            {"type": "tool_result", "tool_use_id": "a", "content": "first"},
            {"type": "tool_result", "tool_use_id": "b", "content": [note("Note."),
                {"type": "text", "text": "second"}]}])
    );
}

#[test]
fn s5_7_notes_after_an_assistant_turn_wait_for_the_next_user_turn() {
    let got = after(json!({"messages": [
        {"role": "user", "content": "hi"},
        {"role": "assistant", "content": "hello"},
        {"role": "system", "content": "A"},
        {"role": "system", "content": "B"},
        {"role": "user", "content": "go on"},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "f", "input": {}}]},
        {"role": "system", "content": "C"},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": [
            {"type": "text", "text": "done"}]}]},
        {"role": "assistant", "content": "ok"},
        {"role": "system", "content": "Late."}]}));
    let joined =
        "<system-reminder>\nA\n</system-reminder>\n<system-reminder>\nB\n</system-reminder>";
    assert_eq!(
        got["messages"][2]["content"],
        json!([{"type": "text", "text": joined}, {"type": "text", "text": "go on"}])
    );
    assert_eq!(
        got["messages"][4]["content"][0]["content"],
        json!([note("C"), {"type": "text", "text": "done"}])
    );
    // Still held at the end (a final assistant turn is a prefill): system.
    assert_eq!(got["system"], "Late.");
    assert_eq!(got["messages"].as_array().unwrap().len(), 6);
}

#[test]
fn s5_7_empty_texts_and_turns_of_another_kind_go_to_system() {
    let got = after(json!({"messages": [
        {"role": "user", "content": "hi"},
        {"role": "system", "content": "   "},
        {"role": "system"},
        {"role": "assistant", "content": "x"},
        {"role": "system", "content": "Odd."},
        {"role": "user", "content": 5}]}));
    // Blank texts are not added; the note for a turn of another kind is.
    assert_eq!(got["system"], "Odd.");
    assert_eq!(got["messages"][2], json!({"role": "user", "content": 5}));
}

#[test]
fn s5_7_list_and_other_contents_are_written_out_python_style() {
    let got = after(json!({"messages": [
        {"role": "system", "content": [
            {"type": "text", "text": "Plain."},
            null,
            "as itself",
            {"type": "image", "n": 1, "ok": true, "none": null, "s": "it's"},
            {"type": "text", "text": ""},
            [1.5, false]]},
        {"role": "system", "content": {"k": "v"}},
        {"role": "user", "content": "hi"}]}));
    assert_eq!(
        got["system"],
        json!([
            {"type": "text", "text": "Plain.\n\nas itself\n\n{'type': 'image', 'n': 1, 'ok': True, 'none': None, 's': \"it's\"}\n\n[1.5, False]"},
            {"type": "text", "text": "{'k': 'v'}"}])
    );
}

#[test]
fn s5_7_claude_code_s_repeated_output_style_reminder_is_dropped() {
    let reminder = "Explanatory output style is active. Remember to follow the specific guidelines for this style.";
    let style = "You are helpful.\n\n# Output Style: Explanatory\nExplain things.";
    let asked = json!({"system": style, "messages": [
        {"role": "user", "content": "hi"},
        {"role": "system", "content": reminder},
        {"role": "assistant", "content": "ok"},
        {"role": "user", "content": "again"},
        {"role": "system", "content": reminder}]});
    let got = after(asked);
    // The first is kept (no kept text held it yet); the repeat is dropped.
    assert_eq!(got["messages"][0]["content"][1], note(reminder));
    assert_eq!(got["messages"][2]["content"], "again");
    // Without the style's heading line, the repeat is kept.
    let got = after(json!({"messages": [
        {"role": "user", "content": "hi"},
        {"role": "system", "content": reminder},
        {"role": "system", "content": reminder}]}));
    assert_eq!(got["messages"][0]["content"].as_array().unwrap().len(), 3);
}
