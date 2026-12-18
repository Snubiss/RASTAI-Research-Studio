"""The prompt set (parity_prompts.py) on the tiny configs: the spike's four prompts, the long one crossing the
sliding window three times, every id inside the config's vocabulary."""

import pytest
from parity_models import read_config
from parity_prompts import (
    CHAT_PROMPT_NAME,
    CODE_PROMPT,
    CONTEXT_LENGTH_KEY,
    LONG_PROMPT_NAME,
    LONG_PROMPT_TOKEN_COUNT,
    SHORT_PROMPT,
    SLIDING_WINDOW_KEY,
    VOCABULARY_SIZE_KEY,
    WINDOW_CROSSINGS,
    ParityPrompt,
    build_parity_prompts,
    check_prompt_fits,
    long_prompt_length,
    scored_positions,
)

GEMMA3_CONFIG = "models/gemma3/config.json"
BOS_ID = 2  # the tiny tokenizer keeps Gemma's ids for its first four tokens


@pytest.fixture(scope="module")
def gemma3_config(fixtures_folder) -> dict:
    return read_config(fixtures_folder / GEMMA3_CONFIG)


@pytest.fixture(scope="module")
def prompts(gemma3_config) -> dict[str, ParityPrompt]:
    return {prompt.name: prompt for prompt in build_parity_prompts(gemma3_config)}


def test_the_four_prompts_of_the_spike_in_its_order(gemma3_config) -> None:
    names = [prompt.name for prompt in build_parity_prompts(gemma3_config)]
    assert names == ["short", "chat", "code", "long"]


def test_plain_prompts_are_the_begin_token_and_one_token_per_character(prompts) -> None:
    assert prompts["short"].token_ids[0] == BOS_ID
    assert len(prompts["short"].token_ids) == 1 + len(SHORT_PROMPT)
    assert len(prompts["code"].token_ids) == 1 + len(CODE_PROMPT)
    assert prompts["short"].forced_positions == frozenset()
    assert scored_positions(prompts["short"]) == list(range(len(prompts["short"].token_ids)))


def test_only_the_chat_prompt_skips_positions(prompts) -> None:
    chat = prompts[CHAT_PROMPT_NAME]
    assert chat.forced_positions
    assert set(scored_positions(chat)).isdisjoint(chat.forced_positions)
    assert len(scored_positions(chat)) + len(chat.forced_positions) == len(chat.token_ids)
    for name in ("short", "code", "long"):
        assert prompts[name].forced_positions == frozenset()


def test_the_long_prompt_crosses_the_sliding_window_three_times(gemma3_config, prompts) -> None:
    long_prompt = prompts[LONG_PROMPT_NAME]
    expected = min(LONG_PROMPT_TOKEN_COUNT, gemma3_config[CONTEXT_LENGTH_KEY])
    assert len(long_prompt.token_ids) == expected
    assert len(long_prompt.token_ids) > WINDOW_CROSSINGS * gemma3_config[SLIDING_WINDOW_KEY]


def test_every_id_fits_the_config(gemma3_config, prompts) -> None:
    for prompt in prompts.values():
        assert max(prompt.token_ids) < gemma3_config[VOCABULARY_SIZE_KEY]
        assert len(prompt.token_ids) <= gemma3_config[CONTEXT_LENGTH_KEY]


def test_a_window_the_long_prompt_cant_cross_three_times_is_refused(gemma3_config) -> None:
    config = dict(gemma3_config, **{SLIDING_WINDOW_KEY: gemma3_config[CONTEXT_LENGTH_KEY] // WINDOW_CROSSINGS + 1})
    with pytest.raises(ValueError, match="doesn't cross the sliding window"):
        long_prompt_length(config)


def test_a_config_without_a_window_takes_the_count_or_its_context(gemma3_config) -> None:
    config = {key: value for key, value in gemma3_config.items() if key != SLIDING_WINDOW_KEY}
    assert long_prompt_length(config) == min(LONG_PROMPT_TOKEN_COUNT, config[CONTEXT_LENGTH_KEY])
    config[CONTEXT_LENGTH_KEY] = 2 * LONG_PROMPT_TOKEN_COUNT
    assert long_prompt_length(config) == LONG_PROMPT_TOKEN_COUNT


def test_an_id_outside_the_vocabulary_or_a_prompt_too_long_is_refused(gemma3_config) -> None:
    vocabulary_size = gemma3_config[VOCABULARY_SIZE_KEY]
    with pytest.raises(ValueError, match=f"token id {vocabulary_size}"):
        check_prompt_fits(ParityPrompt(name="wide", token_ids=(1, vocabulary_size)), gemma3_config)
    too_long = (1,) * (gemma3_config[CONTEXT_LENGTH_KEY] + 1)
    with pytest.raises(ValueError, match="more than the config's"):
        check_prompt_fits(ParityPrompt(name="long", token_ids=too_long), gemma3_config)
