//! The two chat templates the crate knows, rendered without a template engine.

use easylabs_tokenizer::{ChatMessage, ChatOptions, ChatRole, ChatTemplate};

fn message(role: ChatRole, content: &str) -> ChatMessage {
    ChatMessage {
        role,
        content: content.to_owned(),
    }
}

const PROMPT: ChatOptions = ChatOptions {
    add_generation_prompt: true,
    enable_thinking: false,
};
const NO_PROMPT: ChatOptions = ChatOptions {
    add_generation_prompt: false,
    enable_thinking: false,
};

/// Two answers of different length, the second with a thought.
fn two_answers() -> Vec<ChatMessage> {
    vec![
        message(ChatRole::User, "Hallo"),
        message(ChatRole::Assistant, "Hi!"),
        message(ChatRole::User, "Und?"),
        message(
            ChatRole::Assistant,
            "<think>\nNachdenken\n</think>\n\nEine längere Antwort\nmit zwei Zeilen.",
        ),
    ]
}

#[test]
fn smollm2_puts_its_default_system_prompt_first() {
    // Derived by hand from the template text: `{% if loop.first and messages[0]['role'] !=
    // 'system' %}` writes the system prompt of the template first, then each message as
    // `<|im_start|>role\ncontent<|im_end|>\n`, then `<|im_start|>assistant\n` for the prompt.
    let text = ChatTemplate::SmolLm2
        .render(&[message(ChatRole::User, "Guten Morgen")], &PROMPT)
        .unwrap();
    assert_eq!(
        text,
        "<|im_start|>system\nYou are a helpful AI assistant named SmolLM, trained by Hugging \
         Face<|im_end|>\n<|im_start|>user\nGuten Morgen<|im_end|>\n<|im_start|>assistant\n"
    );
}

#[test]
fn smollm2_keeps_a_system_message_and_every_answer_as_written() {
    let mut messages = vec![message(ChatRole::System, " Sei kurz. ")];
    messages.extend(two_answers());
    let text = ChatTemplate::SmolLm2.render(&messages, &NO_PROMPT).unwrap();
    assert_eq!(
        text,
        "<|im_start|>system\n Sei kurz. <|im_end|>\n<|im_start|>user\nHallo<|im_end|>\n\
         <|im_start|>assistant\nHi!<|im_end|>\n<|im_start|>user\nUnd?<|im_end|>\n\
         <|im_start|>assistant\n<think>\nNachdenken\n</think>\n\nEine längere Antwort\n\
         mit zwei Zeilen.<|im_end|>\n"
    );
    assert_eq!(
        ChatTemplate::SmolLm2.render(&[], &PROMPT).unwrap(),
        "<|im_start|>assistant\n"
    );
}

#[test]
fn qwen_closes_an_empty_thought_in_the_generation_prompt() {
    // Derived by hand from the end of the template: `<|im_start|>assistant\n`, then
    // `<think>\n` if `enable_thinking is defined and enable_thinking is true`, else
    // `<think>\n\n</think>\n\n`.
    let messages = [message(ChatRole::User, "Wie viel ist 3 mal 4?")];
    assert_eq!(
        ChatTemplate::Qwen35.render(&messages, &PROMPT).unwrap(),
        "<|im_start|>user\nWie viel ist 3 mal 4?<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
    );
    let thinking = ChatOptions {
        add_generation_prompt: true,
        enable_thinking: true,
    };
    assert_eq!(
        ChatTemplate::Qwen35.render(&messages, &thinking).unwrap(),
        "<|im_start|>user\nWie viel ist 3 mal 4?<|im_end|>\n<|im_start|>assistant\n<think>\n"
    );
}

#[test]
fn qwen_trims_and_shows_the_thought_only_after_the_last_question() {
    let mut messages = vec![message(ChatRole::System, " Sei kurz. \n")];
    messages.extend(two_answers());
    // Before the last question, the thought is dropped and only the answer stays.
    messages[2].content = "<think>\nalt\n</think>\n\nHi! ".to_owned();
    let text = ChatTemplate::Qwen35.render(&messages, &NO_PROMPT).unwrap();
    assert_eq!(
        text,
        "<|im_start|>system\nSei kurz.<|im_end|>\n<|im_start|>user\nHallo<|im_end|>\n\
         <|im_start|>assistant\nHi!<|im_end|>\n<|im_start|>user\nUnd?<|im_end|>\n\
         <|im_start|>assistant\n<think>\nNachdenken\n</think>\n\nEine längere Antwort\n\
         mit zwei Zeilen.<|im_end|>\n"
    );
    // An answer without a thought after the last question gets an empty one.
    let short = [
        message(ChatRole::User, "Frage"),
        message(ChatRole::Assistant, "A"),
    ];
    assert_eq!(
        ChatTemplate::Qwen35.render(&short, &NO_PROMPT).unwrap(),
        "<|im_start|>user\nFrage<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\nA<|im_end|>\n"
    );
}

#[test]
fn qwen_does_not_count_a_tool_response_as_the_question() {
    let messages = [
        message(ChatRole::User, "Frage"),
        message(ChatRole::Assistant, "A"),
        message(ChatRole::User, " <tool_response>x</tool_response>\n"),
    ];
    assert_eq!(
        ChatTemplate::Qwen35.render(&messages, &NO_PROMPT).unwrap(),
        "<|im_start|>user\nFrage<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\nA<|im_end|>\n\
         <|im_start|>user\n<tool_response>x</tool_response><|im_end|>\n"
    );
}

#[test]
fn qwen_trims_white_space_as_python_does() {
    // U+001F is white space for Python's `str.strip`, not for Rust's `str::trim`.
    let messages = [message(ChatRole::User, "\u{1f}\u{a0}Frage\u{3000}\u{1c}")];
    assert_eq!(
        ChatTemplate::Qwen35.render(&messages, &NO_PROMPT).unwrap(),
        "<|im_start|>user\nFrage<|im_end|>\n"
    );
}

#[test]
fn qwen_refuses_what_its_template_refuses() {
    let refused = |messages: &[ChatMessage]| {
        ChatTemplate::Qwen35
            .render(messages, &PROMPT)
            .unwrap_err()
            .code()
    };
    assert_eq!(refused(&[]), "EL-TOK-216");
    assert_eq!(refused(&[message(ChatRole::System, "s")]), "EL-TOK-216");
    assert_eq!(
        refused(&[message(ChatRole::User, "u"), message(ChatRole::System, "s")]),
        "EL-TOK-216"
    );
    assert_eq!(
        refused(&[message(ChatRole::User, "<tool_response>x</tool_response>")]),
        "EL-TOK-216"
    );
}

#[test]
fn an_unknown_template_is_reported_with_its_fingerprint() {
    let template = "{% for m in messages %}{{ m.content }}{% endfor %}";
    let error = ChatTemplate::recognize(template).unwrap_err();
    assert_eq!(error.code(), "EL-TOK-215");
    assert!(
        error
            .to_string()
            .contains(&easylabs_ir::fingerprint(template.as_bytes()))
    );
}
