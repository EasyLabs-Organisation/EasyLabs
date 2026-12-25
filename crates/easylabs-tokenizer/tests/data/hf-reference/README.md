# Reference pairs

The test `hf_reference` reads `smollm2.jsonl` and `qwen35.jsonl` from this folder: texts and
chats with the ids that the Python library `tokenizers` gives them. Without them nothing shows
that this crate gives the same ids as the library. **The files have not been made yet.** While
one is missing, the test prints "skipped: reference file missing" and does not count as
passed.

`make/` holds what makes them, in a container, with nothing installed on the machine itself.
It has not been run yet either.

## Fix the versions once

Needs the network. The versions of the libraries stand in `make/Dockerfile` (`tokenizers`
0.23.2, `transformers` 5.12.1); what is missing are the digest of the image and the checksums
of the packages. In the folder `make`:

1. `docker buildx imagetools inspect python:3.12-slim-bookworm` prints a line `Digest:`. Write
   `python:3.12-slim-bookworm@sha256:<digest>` behind `ARG PYTHON_IMAGE=` in the `Dockerfile`.
2. `docker build --target lock --output type=local,dest=. .` writes `render.txt` and
   `encode.txt`: every package with its version and its SHA-256.

Commit the three files. From then on every run uses the same image and the same packages, and
a package with another checksum is refused. Until then the command below stops with an error.

## Make the files

One command, in the folder `make`:

```
docker build --output type=local,dest=.. --build-context smollm2=<folder> --build-context qwen35=<folder> .
```

The two folders hold the files of the models: SmolLM2-135M-Instruct, revision
`12fd25f77366fa6b3b4b768ec3050bf629380bac`, and Qwen3.5-0.8B. Only `tokenizer.json`,
`tokenizer_config.json`, `config.json` and, for Qwen3.5, `chat_template.jinja` are used. Their
checksums stand in `make/make_reference.py`, and a file with another one is refused. The network
is used to load the image and the packages; the two scripts run without it.

Then run the test with `EASYLABS_HF_SMOLLM2_DIR` and `EASYLABS_HF_QWEN35_DIR` set to the same
folders and `EASYLABS_HF_REQUIRE=1`. It prints how many pairs agree. If a pair does not agree, the
crate or its documentation is wrong, not the file. Commit the two files, and let `hf_reference`
fail from then on when one of them is missing.
