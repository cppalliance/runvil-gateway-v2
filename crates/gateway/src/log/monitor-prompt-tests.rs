use super::text;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn body(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => panic!("not an object"),
    }
}

#[test]
fn s21_16_system_instructions_roles_images_tool_calls() {
    // OpenAI chat: text parts joined by line breaks, pictures as [image],
    // other parts by their type, a tool-calling turn without text.
    let chat = body(json!({
        "model": "m",
        "messages": [
            {"role": "system", "content": "Be brief."},
            {"role": "user", "content": [
                {"type": "text", "text": "What is this?"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}},
                {"type": "input_audio", "input_audio": {"data": "BBBB"}},
                {"type": "text", "text": "And this?"}
            ]},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c", "type": "function", "function": {"name": "f", "arguments": "{}"}}
            ]},
            {"role": "tool", "content": "42"}
        ]
    }));
    assert_eq!(
        text("/v1/chat/completions", &chat),
        "system: Be brief.\n\nuser: What is this?\n[image]\n[input_audio]\nAnd this?\n\nassistant: [tool calls]\n\ntool: 42"
    );
    // Anthropic: `system` first (text or blocks), image blocks as [image].
    let messages = body(json!({
        "system": [{"type": "text", "text": "Rules."}, {"type": "text", "text": "More."}],
        "messages": [
            {"role": "user", "content": [
                {"type": "image", "source": {"type": "base64", "data": "CCCC"}},
                {"type": "text", "text": "Look."}
            ]},
            {"role": "assistant", "content": [{"type": "tool_use", "name": "f", "input": {}}]}
        ]
    }));
    assert_eq!(
        text("/v1/messages", &messages),
        "system: Rules.\nMore.\n\nuser: [image]\nLook.\n\nassistant: [tool_use]"
    );
    // Responses: `instructions` first, `input` as text or as items.
    let responses = body(json!({
        "instructions": "Answer in French.",
        "input": [
            {"role": "user", "content": [
                {"type": "input_text", "text": "Hello"},
                {"type": "input_image", "image_url": "data:image/png;base64,DDDD"}
            ]},
            {"type": "function_call_output", "call_id": "c", "output": "ok"}
        ]
    }));
    assert_eq!(
        text("/v1/responses", &responses),
        "system: Answer in French.\n\nuser: Hello\n[image]\n\nfunction_call_output: [function_call_output]"
    );
    let plain = body(json!({"input": "Just this."}));
    assert_eq!(text("/v1/responses", &plain), "user: Just this.");
    // Old-style completions keep their prompt; one that is not text as JSON.
    let old = body(json!({"prompt": "Once upon"}));
    assert_eq!(text("/v1/completions", &old), "Once upon");
    let tokens = body(json!({"prompt": [1, 2, 3]}));
    assert_eq!(text("/v1/completions", &tokens), "[1,2,3]");
    // Nothing of the picture's data, a header or a key is ever kept.
    let all = text("/v1/chat/completions", &chat) + &text("/v1/messages", &messages);
    for data in ["AAAA", "BBBB", "CCCC"] {
        assert!(!all.contains(data), "{all}");
    }
}
