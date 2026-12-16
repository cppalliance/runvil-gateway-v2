use super::full;
use super::turn_boundary;
#[test]
fn s5_26_the_full_list_holds_every_word_of_the_table() {
    let words = full();
    for text in [
        "<|im_start|>",
        "<|im_end|>",
        "<|endoftext|>",
        "<tool_call>",
        "</tool_call>",
        "<|vision_start|>",
        "<tool_response>",
        "</tool_response>",
        "<function=",
        "<parameter=",
        "<|begin_of_text|>",
        "<|start_header_id|>",
        "<|end_header_id|>",
        "<|eot_id|>",
        "<|image|>",
        "<s>",
        "</s>",
        "[INST]",
        "[/INST]",
        "<<SYS>>",
        "<</SYS>>",
        "<|channel|>",
        "<|message|>",
        "<|end|>",
        "<|return|>",
        "<|call|>",
        "<|system|>",
        "<|user|>",
        "<|assistant|>",
        "[gMASK]",
        "<|tool_calls_section_begin|>",
        "<|im_user|>",
        "<|im_assistant|>",
        "<|im_system|>",
        "<|im_middle|>",
        "<think>",
        "</think>",
        "<｜begin▁of▁sentence｜>",
        "<｜end▁of▁sentence｜>",
        "<｜User｜>",
        "<｜Assistant｜>",
        "<｜tool▁calls▁begin｜>",
        "<｜tool▁calls▁end｜>",
        "<｜tool▁call▁begin｜>",
        "<｜tool▁call▁end｜>",
        "<｜tool▁sep｜>",
        "<｜tool▁outputs▁begin｜>",
        "<｜tool▁outputs▁end｜>",
        "<｜tool▁output▁begin｜>",
        "<｜tool▁output▁end｜>",
        "<|START_OF_TURN_TOKEN|>",
        "<|END_OF_TURN_TOKEN|>",
        "<|SYSTEM_TOKEN|>",
        "<|USER_TOKEN|>",
        "<|CHATBOT_TOKEN|>",
        "<start_of_turn>",
        "<end_of_turn>",
        "[SYSTEM_PROMPT]",
        "[AVAILABLE_TOOLS]",
        "[TOOL_RESULTS]",
        "[TOOL_CALLS]",
        "[PREFIX]",
        "[MIDDLE]",
        "[SUFFIX]",
        "<|tool|>",
        r#"<function name=""#,
        "<start_of_image>",
        "<bos>",
        "<eos>",
    ] {
        assert_ne!(words.disarm(text), text, "{text}");
    }
}

#[test]
fn s5_26_the_turn_boundary_list_leaves_out_thinking_channel_and_tool_call_words() {
    let words = turn_boundary();
    for text in [
        "<think>",
        "</think>",
        "<|channel|>",
        "<tool_call>",
        "</tool_call>",
        "<function=",
        "<parameter=",
        r#"<function name=""#,
        "<|tool_calls_section_begin|>",
        "[TOOL_CALLS]",
        "<｜tool▁calls▁begin｜>",
        "<｜tool▁calls▁end｜>",
        "<｜tool▁call▁begin｜>",
        "<｜tool▁call▁end｜>",
        "<｜tool▁sep｜>",
    ] {
        assert_eq!(words.disarm(text), text, "{text}");
    }
    // Tool-result words and turn words stay.
    for text in [
        "<tool_response>",
        "</tool_response>",
        "<|tool|>",
        "<|im_start|>",
        "<|im_end|>",
        "<s>",
        "[INST]",
        "<<SYS>>",
        "<｜tool▁outputs▁begin｜>",
        "<｜User｜>",
        "<|message|>",
    ] {
        assert_ne!(words.disarm(text), text, "{text}");
    }
}
