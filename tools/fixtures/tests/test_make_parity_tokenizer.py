"""tools/fixtures/make_parity_tokenizer.py writes exactly the committed parity tokenizer (fixtures/parity/).

If this fails, either the generator changed or someone edited a fixture by hand. Every token id is part of the parity
prompts, so the fix is to undo the change, not to regenerate.
"""

from pathlib import Path

import pytest

import make_parity_tokenizer

# This file sits in tools/fixtures/tests/.
REPO_ROOT = Path(__file__).resolve().parents[3]
COMMITTED_FOLDER = REPO_ROOT / "fixtures" / "parity"


@pytest.mark.parametrize(
    "file_name", [make_parity_tokenizer.TOKENIZER_FILE_NAME, make_parity_tokenizer.TOKENIZER_CONFIG_FILE_NAME]
)
def test_the_generator_writes_the_committed_bytes(tmp_path, file_name):
    make_parity_tokenizer.write_fixtures(tmp_path)
    assert (tmp_path / file_name).read_bytes() == (COMMITTED_FOLDER / file_name).read_bytes()


def test_the_default_output_folder_is_the_committed_one():
    assert make_parity_tokenizer.DEFAULT_OUTPUT_FOLDER == COMMITTED_FOLDER


def test_every_id_fits_the_smallest_tiny_vocabulary():
    vocabulary = make_parity_tokenizer.vocabulary()
    assert max(vocabulary.values()) < make_parity_tokenizer.MAX_VOCABULARY_SIZE
    assert [vocabulary[token] for token in ("<pad>", "<eos>", "<bos>", "<unk>")] == [0, 1, 2, 3]


def test_text_round_trips_one_token_per_character():
    tokenizer = make_parity_tokenizer.build_tokenizer()
    text = "<start_of_turn>user\nHi there.<end_of_turn>\n"
    encoding = tokenizer.encode(text, add_special_tokens=False)
    assert len(encoding.ids) == 2 + len("user\nHi there.\n")
    assert tokenizer.decode(encoding.ids, skip_special_tokens=False) == text
