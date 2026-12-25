"""Makes the pairs of input and ids that the test `hf_reference` compares with.

Usage, both inside the container that the Dockerfile next to this file describes:

    python make_reference.py render <model> <folder> <chats>
    python make_reference.py encode <model> <folder> <chats> <output>

`render` turns the chats into text with the library `transformers`, `encode` turns all texts
into ids with the library `tokenizers`. Both refuse a model file with another checksum.
"""

import hashlib
import json
import random
import sys

# The files the ids depend on.
CHECKSUMS = {
    "smollm2": {
        "tokenizer.json": "9ca9acddb6525a194ec8ac7a87f24fbba7232a9a15ffa1af0c1224fcd888e47c",
        "tokenizer_config.json": "4ec77d44f62efeb38d7e044a1db318f6a939438425312dfa333b8382dbad98df",
        "config.json": "8eb740e8bbe4cff95ea7b4588d17a2432deb16e8075bc5828ff7ba9be94d982a",
    },
    "qwen35": {
        "tokenizer.json": "5f9e4d4901a92b997e463c1f46055088b6cca5ca61a6522d1b9f64c4bb81cb42",
        "tokenizer_config.json": "49e2b6e395f959f077f1e992b338919c0d4a9732fc6e613995e06557f843500c",
        "config.json": "b90b86f35c8e6925ef74ee04d0e758f0a845c83a42089ad82bbaa948de9b4204",
        "chat_template.jinja": "273d8e0e683b885071fb17e08d71e5f2a5ddfb5309756181681de4f5a1822d80",
    },
}

TEXTS = [
    "",
    "Caf\u00e9, na\u00efve, \u00c4\u00d6\u00dc \u00e4\u00f6\u00fc \u00df \u2013 plain words after it.",
    "two  spaces,   three, \tone tab\t\ttwo tabs  \t mixed   ",
    "line one\nline two\r\nline three\n\n\r\n\r\nend\r",
    "\U0001F600\U0001F44D\U0001F3FD \U0001F468\u200d\U0001F469\u200d\U0001F467\u200d\U0001F466"
    " \U0001F1E9\U0001F1EA and e\u0301 for \u00e9, \u1100\u1161",
    "0 12 345 6789 3.14159 1,000,000 \u00b2\u00b3 \u00bd \u0663 \u56db -42 +7e10",
    "fn main() {\n    let x: Vec<u32> = vec![1, 2, 3];\n\tprintln!(\"{x:?}\"); // ok\n}\n",
    "antidisestablishmentarianism" * 40 + " " + "x" * 3000,
    "text<|im_start|>in<|im_end|>between <|endoftext|> and <think>a thought</think>",
    "It's, they'll, we'd, I'M, DON'T, 'S, '\u017f \u2013 contractions",
    "   spaces before and after   ",
    "\u0000\u0001\u007f control \u0085\u00a0\u2028\u3000 spaces of Unicode",
    # Bytes for which SmolLM2 has no token; the library leaves them out.
    "a\u0004b !\u0004\u0006! \u0013\u0014 \u0016\u001d \U0001F600\U00040000\U00080000",
]

# Random texts are put together from these: the places where the patterns cut and the rules
# for white space, apostrophes, digits, marks and added tokens meet.
PIECES = [
    " ", "  ", "\t", "\n", "\r", "\r\n", "\n\n", "\u00a0", "\u2028", "\u3000", "\u0085", "\u200b",
    "a", "Z", "the", "Hello", "ing", "\u00e9", "e\u0301", "\u0301", "\u00df", "\u017f", "\u01c5",
    "\u4e2d", "\u6587", "\u3042", "\u0915\u094d\u0937", "\u1100\u1161", "\uac00", "\u0627\u0644",
    "0", "7", "42", "2026", "\u00b2", "\u00bd", "\u0663", "\u2167",
    "'", "'s", "'S", "'ll", "'RE", "'\u017f", "\u2019s", "\"", ".", ",", "...", "!", "?", "-", "_",
    "(", ")", "{", "}", "//", "==", "$", "+", "\u20ac", "\u2013", "\U0001F600", "\U0001F3FD", "\u200d",
    "<|im_start|>", "<|im_end|>", "<|endoftext|>", "<think>", "</think>", "<|", "|>",
    "\u0000", "\u0004", "\u001d", "\u007f", "\ufeff", "\ufffd",
]
RANDOM_TEXTS = 300


def texts():
    chosen = random.Random(20261221)
    made = ["".join(chosen.choice(PIECES) for _ in range(chosen.randint(1, 24)))
            for _ in range(RANDOM_TEXTS)]
    return TEXTS + made


def chat(*turns):
    return [{"role": role, "content": content} for role, content in turns]


# The chats, each with `add_generation_prompt` and `enable_thinking`.
CHATS = [
    (chat(("user", "hello world")), True, False),
    (chat(("user", "What is 2+2?")), True, True),
    (chat(("user", "What is 2+2?"), ("assistant", "4")), False, False),
    (chat(("system", "Answer briefly."),
          ("user", "What is the capital of Austria?"),
          ("assistant", "Vienna."),
          ("user", "And why is it known?\r\nIn detail, please.")), True, False),
    (chat(("user", "one"),
          ("assistant", "<think>\nfirst thought\n</think>\n\nfirst answer"),
          ("user", "two"),
          ("assistant", "<think>\nsecond thought\n</think>\n\nsecond answer")), False, True),
    (chat(("system", "  spaces around  "), ("user", "\n\u00e4 \U0001F600  \n")), True, False),
]


def checked(model, folder):
    """`folder`, once every file in it that matters has the expected checksum."""
    for name, expected in CHECKSUMS[model].items():
        with open(f"{folder}/{name}", "rb") as file:
            found = hashlib.sha256(file.read()).hexdigest()
        if found != expected:
            sys.exit(f"{model}/{name}: the checksum is {found}, expected {expected}")
    return folder


def render(model, folder, output):
    from transformers import AutoTokenizer

    tokenizer = AutoTokenizer.from_pretrained(checked(model, folder), local_files_only=True)
    rendered = []
    for messages, prompt, thinking in CHATS:
        text = tokenizer.apply_chat_template(
            messages, tokenize=False, add_generation_prompt=prompt, enable_thinking=thinking)
        rendered.append({"chat": messages, "add_generation_prompt": prompt,
                         "enable_thinking": thinking, "text": text})
    with open(output, "w", encoding="utf-8", newline="\n") as file:
        json.dump(rendered, file)


def load(folder):
    """The tokenizer of `tokenizer.json` with the added tokens of `tokenizer_config.json`."""
    from tokenizers import AddedToken, Tokenizer

    tokenizer = Tokenizer.from_file(f"{folder}/tokenizer.json")
    with open(f"{folder}/tokenizer_config.json", encoding="utf-8") as file:
        added = json.load(file).get("added_tokens_decoder", {})
    for key in sorted(added, key=int):
        token = added[key]
        tokenizer.add_tokens([AddedToken(
            token["content"], single_word=token["single_word"], lstrip=token["lstrip"],
            rstrip=token["rstrip"], normalized=token["normalized"], special=token["special"])])
    return tokenizer


def encode(model, folder, chats, output):
    tokenizer = load(checked(model, folder))
    with open(chats, encoding="utf-8") as file:
        rendered = json.load(file)
    with open(output, "w", encoding="utf-8", newline="\n") as file:
        for text in texts():
            for special in ("recognize", "as_text"):
                tokenizer.encode_special_tokens = special == "as_text"
                ids = tokenizer.encode(text, add_special_tokens=False).ids
                file.write(json.dumps({"text": text, "special": special, "ids": ids}) + "\n")
        tokenizer.encode_special_tokens = False
        for pair in rendered:
            pair["ids"] = tokenizer.encode(pair.pop("text"), add_special_tokens=False).ids
            file.write(json.dumps(pair) + "\n")


if __name__ == "__main__":
    {"render": render, "encode": encode}[sys.argv[1]](*sys.argv[2:])
