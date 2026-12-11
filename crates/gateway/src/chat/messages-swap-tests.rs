//! S-14.12: picture links in an Anthropic token count never reach the
//! model server.

use super::PIXEL;
use super::swapped;
use base64::Engine as _;
use serde_json::Value;
use serde_json::json;
fn image(url: &str) -> Value {
    json!({"type": "image", "source": {"type": "url", "url": url}})
}

fn pixel() -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": PIXEL}})
}

/// `request` after the swap, or the refusal's message.
fn after(request: Value) -> Result<Value, String> {
    let Value::Object(mut object) = request else {
        panic!("not an object");
    };
    match swapped(&mut object) {
        Ok(()) => Ok(Value::Object(object)),
        Err(error) => {
            assert_eq!(error.status().as_u16(), 400);
            Err(error.message().to_owned())
        }
    }
}

#[test]
fn s14_12_the_pixel_is_a_one_by_one_png() {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(PIXEL)
        .unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(&bytes[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
}

#[test]
fn s14_12_https_links_become_the_pixel_and_other_pictures_stay() {
    let data = "data:image/png;base64,AAAA";
    let bare = "iVBORw0KGgoAAAANSUhEUg";
    let base64 = json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "AAAA"}});
    let asked = json!({"messages": [
        {"role": "user", "content": [
            {"type": "text", "text": "look"},
            image("https://example.com/a.png"),
            image(data),
            image(&format!("  {bare}")),
            base64,
            {"type": "tool_result", "tool_use_id": "t", "content": [image("HTTPS://example.com/b.png")]}]},
        {"role": "user", "content": "no pictures"}]});
    let got = after(asked).unwrap();
    assert_eq!(
        got,
        json!({"messages": [
            {"role": "user", "content": [
                {"type": "text", "text": "look"},
                pixel(),
                image(data),
                image(&format!("  {bare}")),
                base64,
                {"type": "tool_result", "tool_use_id": "t", "content": [pixel()]}]},
            {"role": "user", "content": "no pictures"}]})
    );
}

#[test]
fn s14_12_other_schemes_are_refused() {
    let refused = |scheme: &str| {
        format!(
            "Unsupported image URL scheme ('{scheme}:'). Send the image over https, or as a base64 data URL."
        )
    };
    let asked = |url: &str| json!({"messages": [{"role": "user", "content": [image(url)]}]});
    assert_eq!(
        after(asked("http://example.com/a.png")),
        Err(refused("http"))
    );
    assert_eq!(after(asked("FILE:///c:/secret.png")), Err(refused("file")));
    assert_eq!(
        after(asked("averyveryverylongscheme://x")),
        Err(refused("averyveryverylon"))
    );
    // Inside a tool result too.
    let inside = json!({"messages": [{"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "t", "content": [image("ftp://x/y.png")]}]}]});
    assert_eq!(after(inside), Err(refused("ftp")));
}

#[test]
fn s14_12_links_nested_in_any_block_list_and_any_turn_are_swapped_or_refused() {
    let nested = |url: &str| {
        json!({"messages": [{"role": "user", "content": [
            {"type": "document", "source": {"type": "content", "content": [
                {"type": "text", "text": "page"},
                {"type": "search_result", "content": [image(url)]}]}}]}]})
    };
    let got = after(nested("https://example.com/a.png")).unwrap();
    assert_eq!(
        got["messages"][0]["content"][0]["source"]["content"][1]["content"][0],
        pixel()
    );
    assert_eq!(
        after(nested("http://169.254.169.254/latest/meta-data")),
        Err("Unsupported image URL scheme ('http:'). Send the image over https, or as a base64 data URL.".to_owned())
    );
    // An assistant turn is no way around it.
    let assistant = json!({"messages": [{"role": "assistant", "content": [image("https://example.com/b.png")]}]});
    assert_eq!(
        after(assistant).unwrap()["messages"][0]["content"][0],
        pixel()
    );
    let assistant = json!({"messages": [{"role": "assistant", "content": [image("ftp://x/y")]}]});
    assert!(after(assistant).is_err());
}

#[test]
fn s14_12_openai_style_image_url_blocks_are_treated_the_same() {
    let data_pixel = format!("data:image/png;base64,{PIXEL}");
    let asked = json!({"messages": [{"role": "assistant", "content": [
        {"type": "image_url", "image_url": {"url": "https://example.com/a.png", "detail": "low"}},
        {"type": "image_url", "image_url": "https://example.com/b.png"},
        {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAAA"}}]}]});
    let got = after(asked).unwrap();
    assert_eq!(
        got["messages"][0]["content"],
        json!([
            {"type": "image_url", "image_url": {"url": data_pixel, "detail": "low"}},
            {"type": "image_url", "image_url": data_pixel},
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAAA"}}])
    );
    let refused = json!({"messages": [{"role": "user", "content": [
        {"type": "image_url", "image_url": {"url": "http://169.254.169.254/x"}}]}]});
    assert!(after(refused).is_err());
}

#[test]
fn s14_12_any_url_source_or_image_url_is_swapped_whatever_its_block_type() {
    let source = json!({"type": "base64", "media_type": "image/png", "data": PIXEL});
    let asked = json!({"messages": [{"role": "user", "content": [
        {"type": "future_block", "source": {"type": "url", "url": "https://example.com/a.png"}},
        {"image_url": {"url": "https://example.com/b.png"}},
        {"note": {"image_url": "https://example.com/c.png"}}]}]});
    let got = after(asked).unwrap();
    let data_pixel = format!("data:image/png;base64,{PIXEL}");
    assert_eq!(
        got["messages"][0]["content"],
        json!([
            {"type": "future_block", "source": source},
            {"image_url": {"url": data_pixel}},
            {"note": {"image_url": data_pixel}}])
    );
    let refused = json!({"messages": [{"role": "user", "content": [
        {"source": {"type": "url", "url": "http://169.254.169.254/x"}}]}]});
    assert!(after(refused).is_err());
}

#[test]
fn s14_12_links_in_system_blocks_are_swapped_too() {
    let asked = json!({"system": [{"type": "text", "text": "s"},
        {"type": "image", "source": {"type": "url", "url": "https://example.com/s.png"}}],
        "messages": []});
    let got = after(asked).unwrap();
    assert_eq!(got["system"][1], pixel());
    let refused = json!({"system": [{"type": "image", "source": {"type": "url", "url": "file:///x"}}],
        "messages": []});
    assert!(after(refused).is_err());
}
