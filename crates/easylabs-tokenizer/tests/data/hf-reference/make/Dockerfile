# Makes smollm2.jsonl and qwen35.jsonl, see ../README.md. Nothing is installed on the machine
# itself: the only things that leave the container are the files of the last stage.

# The image by name and digest: python:3.12-slim-bookworm@sha256:<digest>. Not filled in yet;
# without it the build stops at the first line that needs it. See "Fix the versions once".
ARG PYTHON_IMAGE=

FROM --platform=linux/amd64 ${PYTHON_IMAGE} AS python
ENV HF_HUB_OFFLINE=1 \
    TRANSFORMERS_OFFLINE=1 \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_DISABLE_PIP_VERSION_CHECK=1 \
    PIP_NO_CACHE_DIR=1
WORKDIR /work

# Only for "Fix the versions once": writes the two lists of packages with their checksums.
FROM python AS resolve
COPY lock.py ./
RUN python lock.py render.txt transformers==5.12.1 jinja2==3.1.6
RUN python lock.py encode.txt tokenizers==0.23.2
FROM scratch AS lock
COPY --from=resolve /work/render.txt /work/encode.txt /

# The chats become text with the templates, as `transformers` does it.
FROM python AS render
COPY render.txt ./
RUN pip install --require-hashes --only-binary=:all: --no-deps -r render.txt
COPY make_reference.py ./
COPY --from=smollm2 tokenizer.json tokenizer_config.json config.json /models/smollm2/
COPY --from=qwen35 tokenizer.json tokenizer_config.json config.json chat_template.jinja /models/qwen35/
RUN --network=none python make_reference.py render smollm2 /models/smollm2 smollm2.chats.json
RUN --network=none python make_reference.py render qwen35 /models/qwen35 qwen35.chats.json

# The texts become ids. A stage of its own, so that the version of `tokenizers` is the one
# named above and not the one `transformers` asks for.
FROM python AS encode
COPY encode.txt ./
RUN pip install --require-hashes --only-binary=:all: --no-deps -r encode.txt
COPY make_reference.py ./
COPY --from=render /models /models
COPY --from=render /work/smollm2.chats.json /work/qwen35.chats.json ./
RUN --network=none python make_reference.py encode smollm2 /models/smollm2 smollm2.chats.json smollm2.jsonl
RUN --network=none python make_reference.py encode qwen35 /models/qwen35 qwen35.chats.json qwen35.jsonl

FROM scratch
COPY --from=encode /work/smollm2.jsonl /work/qwen35.jsonl /
