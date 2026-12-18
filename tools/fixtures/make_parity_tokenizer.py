"""Writes fixtures/parity/tokenizer.json and tokenizer_config.json, the parity harness's tiny tokenizer
(fixtures/parity/README.md).

The tiny configs of the parity suite have a vocabulary of 96 (fixtures/models/), so a real tokenizer's ids don't fit
them, and huggingface.co is never reached by a test. This tokenizer has one token per character: Gemma's four
special tokens at Gemma's own ids (<pad> 0, <eos> 1, <bos> 2, <unk> 3), the two chat-turn markers, then printable
ASCII without the characters prose and code rarely need. A character outside the list becomes <unk>. The tokenizer
is a BPE model with no merges, so every character is its own token and the offsets map one token to one character;
the special tokens are split out first, so `<start_of_turn>` written in a rendered template is one token, as in the
spike's Gemma tokenizer. The chat template beside them (chat_template.jinja) is not written here: it is Gemma 3's
template as text (README.md says where it comes from).

Usage, from the repository root:
    .dev/envs/cpu/bin/python tools/fixtures/make_parity_tokenizer.py [output_folder]
The output folder defaults to fixtures/parity.
"""

import json
import sys
from pathlib import Path

from tokenizers import Tokenizer, decoders, models

DEFAULT_OUTPUT_FOLDER = Path(__file__).resolve().parents[2] / "fixtures" / "parity"
TOKENIZER_FILE_NAME = "tokenizer.json"
TOKENIZER_CONFIG_FILE_NAME = "tokenizer_config.json"
# The smallest vocabulary among the tiny configs (fixtures/models/*/config.json): every id must fit it.
MAX_VOCABULARY_SIZE = 96

PAD_TOKEN = "<pad>"
EOS_TOKEN = "<eos>"
BOS_TOKEN = "<bos>"
UNKNOWN_TOKEN = "<unk>"
START_OF_TURN_TOKEN = "<start_of_turn>"
END_OF_TURN_TOKEN = "<end_of_turn>"
# In id order: the first four at Gemma's ids, so the tiny Gemma config's pad, eos and bos ids mean the same tokens.
SPECIAL_TOKENS = [PAD_TOKEN, EOS_TOKEN, BOS_TOKEN, UNKNOWN_TOKEN, START_OF_TURN_TOKEN, END_OF_TURN_TOKEN]
# Printable ASCII and the newline, less ` ~ ^ | \ { } @ $ % & so that the vocabulary fits 96 ids. The order is part of
# the fixture: changing it changes every id.
CHARACTERS = "\n abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.,:;!?'\"()[]_-+=*/#<>"
# transformers loads tokenizer.json as it is with its generic tokenizers-backed class.
TOKENIZER_CLASS = "PreTrainedTokenizerFast"
JSON_INDENT = 2


def vocabulary() -> dict[str, int]:
    tokens = SPECIAL_TOKENS + list(CHARACTERS)
    if len(set(tokens)) != len(tokens):
        raise ValueError("a token is listed twice")
    if len(tokens) > MAX_VOCABULARY_SIZE:
        raise ValueError(f"{len(tokens)} tokens don't fit a vocabulary of {MAX_VOCABULARY_SIZE}")
    return {token: index for index, token in enumerate(tokens)}


def build_tokenizer() -> Tokenizer:
    tokenizer = Tokenizer(models.BPE(vocab=vocabulary(), merges=[], unk_token=UNKNOWN_TOKEN))
    tokenizer.add_special_tokens(SPECIAL_TOKENS)
    # Fuse joins the decoded tokens with no space between them, so decoding gives back the text.
    tokenizer.decoder = decoders.Fuse()
    return tokenizer


def tokenizer_config() -> dict:
    return {
        "tokenizer_class": TOKENIZER_CLASS,
        "bos_token": BOS_TOKEN,
        "eos_token": EOS_TOKEN,
        "pad_token": PAD_TOKEN,
        "unk_token": UNKNOWN_TOKEN,
        "additional_special_tokens": [START_OF_TURN_TOKEN, END_OF_TURN_TOKEN],
    }


def write_fixtures(output_folder: Path) -> None:
    output_folder.mkdir(parents=True, exist_ok=True)
    tokenizer_text = build_tokenizer().to_str(pretty=True)
    (output_folder / TOKENIZER_FILE_NAME).write_text(tokenizer_text + "\n", encoding="utf-8")
    config_text = json.dumps(tokenizer_config(), indent=JSON_INDENT, ensure_ascii=False)
    (output_folder / TOKENIZER_CONFIG_FILE_NAME).write_text(config_text + "\n", encoding="utf-8")


def main() -> None:
    output_folder = Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_OUTPUT_FOLDER
    write_fixtures(output_folder)
    print(f"wrote {TOKENIZER_FILE_NAME} and {TOKENIZER_CONFIG_FILE_NAME} to {output_folder}")


if __name__ == "__main__":
    main()
