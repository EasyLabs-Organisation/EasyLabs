# Published examples

`qwen35-trl-6361.ids` holds the 234 ids that https://github.com/huggingface/trl/issues/6361
(Qwen/Qwen3.5-4B, transformers 5.12.1) prints for a conversation of two turns. Only the ids
are kept here, not the text of the issue. The test `hf_real` checks that the text the ids
stand for encodes to the same ids, and that the chat template gives the first 19 ids for the
user message read back from them.
