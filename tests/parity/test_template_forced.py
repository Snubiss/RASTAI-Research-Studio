"""template_forced.py on Gemma 3's chat template (fixtures/parity/chat_template.jinja) with the tiny tokenizer, whose
tokens are one character each (plus whole special tokens), so the expected positions can be worked out by hand.

The expected answer is built a second way here: each conversation is written out as its pieces, each marked as the
template's or a message's, and the test checks that those pieces are exactly what the template rendered before it
reads the forced positions off them.
"""

import pytest
from hf_reference import load_reference_tokenizer, render_chat
from parity_prompts import CHAT_MESSAGES, TINY_TOKENIZER_FOLDER, chat_prompt
from template_forced import find_template_forced_positions, message_spans, sentinel_messages

BOS = "<bos>"
START = "<start_of_turn>"
END = "<end_of_turn>"
SPECIAL_TOKENS = (BOS, START, END)
# The spike's hand-written chat prompt (spike/src/rastai_spike/prompts.py), which the template must reproduce.
SPIKE_CHAT_TEXT = (
    "<bos><start_of_turn>user\nExplain in two sentences why the sky is blue.<end_of_turn>\n<start_of_turn>model\n"
)
TEMPLATE = "template"
MESSAGE = "message"


@pytest.fixture(scope="module")
def tokenizer():
    return load_reference_tokenizer(TINY_TOKENIZER_FOLDER)


def piece_tokens(text: str) -> list[str]:
    """The tiny tokenizer's split of a piece: whole special tokens, every other character alone."""
    tokens = []
    position = 0
    while position < len(text):
        special = next((token for token in SPECIAL_TOKENS if text.startswith(token, position)), None)
        step = len(special) if special else 1
        tokens.append(text[position : position + step])
        position += step
    return tokens


def expected_forced_positions(pieces: list[tuple[str, str]]) -> tuple[str, frozenset[int]]:
    """The rendered text and the forced positions of a conversation written as (owner, text) pieces."""
    owners = []
    for owner, text in pieces:
        owners += [owner] * len(piece_tokens(text))
    forced = {position for position in range(len(owners) - 1) if owners[position + 1] == TEMPLATE}
    return "".join(text for _, text in pieces), frozenset(forced)


def forced_positions_of(tokenizer, messages: list[dict]) -> tuple[str, frozenset[int]]:
    return render_chat(tokenizer, messages).text, chat_prompt(tokenizer, "chat", messages).forced_positions


def spans_of(tokenizer, messages: list[dict]) -> list[tuple[int, int]]:
    replaced, sentinels = sentinel_messages(messages)
    sentinel_text = render_chat(tokenizer, replaced).text
    contents = [message["content"] for message in messages]
    return message_spans(render_chat(tokenizer, messages).text, sentinel_text, sentinels, contents)


def test_template_forced_positions_are_found_on_the_gemma_chat_template(tokenizer) -> None:
    content = CHAT_MESSAGES[0]["content"]
    text, forced = forced_positions_of(tokenizer, CHAT_MESSAGES)
    assert text == SPIKE_CHAT_TEXT
    # <bos>, <start_of_turn>, "user\n" (7 tokens), the content, then <end_of_turn>, "\n", <start_of_turn>,
    # "model\n" (9 tokens). Forced: positions 0-5, whose next tokens are the opening's, and from the content's last
    # character to the one before the last token. Not forced: position 6 (the newline before the content), the
    # content but its last character, and the last position, where the model's reply begins.
    length = 7 + len(content) + 9
    assert forced == frozenset(range(0, 6)) | frozenset(range(6 + len(content), length - 1))
    # Spike 01b's flipped position: <start_of_turn> before "model", whose next token the template forces.
    assert length - 8 in forced


def test_positions_whose_next_token_is_message_text_are_not_flagged(tokenizer) -> None:
    rendered = render_chat(tokenizer, CHAT_MESSAGES)
    forced = chat_prompt(tokenizer, "chat", CHAT_MESSAGES).forced_positions
    (content_start, content_end) = spans_of(tokenizer, CHAT_MESSAGES)[0]
    for position in range(len(rendered.token_ids) - 1):
        next_start, _ = rendered.offsets[position + 1]
        if content_start <= next_start < content_end:
            assert position not in forced, position
    assert len(rendered.token_ids) - 1 not in forced


def test_a_system_message_and_several_turns(tokenizer) -> None:
    """Gemma 3's template puts the system message at the top of the first user turn, followed by a blank line the
    template writes, and trims every message."""
    messages = [
        {"role": "system", "content": "Be brief."},
        {"role": "user", "content": "  Why is it blue?  "},
        {"role": "assistant", "content": "Rayleigh scattering."},
        {"role": "user", "content": "And red at dusk?"},
    ]
    text, forced = forced_positions_of(tokenizer, messages)
    expected_text, expected_forced = expected_forced_positions(
        [
            (TEMPLATE, f"{BOS}{START}user\n"),
            (MESSAGE, "Be brief."),
            (TEMPLATE, "\n\n"),
            (MESSAGE, "Why is it blue?"),
            (TEMPLATE, f"{END}\n{START}model\n"),
            (MESSAGE, "Rayleigh scattering."),
            (TEMPLATE, f"{END}\n{START}user\n"),
            (MESSAGE, "And red at dusk?"),
            (TEMPLATE, f"{END}\n{START}model\n"),
        ]
    )
    assert text == expected_text
    assert forced == expected_forced


def test_the_chat_prompt_carries_its_forced_positions(tokenizer) -> None:
    prompt = chat_prompt(tokenizer, "chat", CHAT_MESSAGES)
    rendered = render_chat(tokenizer, CHAT_MESSAGES)
    assert prompt.token_ids == rendered.token_ids
    assert prompt.forced_positions == find_template_forced_positions(
        rendered.offsets, spans_of(tokenizer, CHAT_MESSAGES)
    )


# ---- a message is never found inside the template's own text (M2-08 review, B2) ----


def one_user_turn(placed: str) -> list[tuple[str, str]]:
    """The pieces of a conversation of one user message, placed as `placed`, with the generation prompt."""
    return [
        (TEMPLATE, f"{BOS}{START}user\n"),
        (MESSAGE, placed),
        (TEMPLATE, f"{END}\n{START}model\n"),
    ]


@pytest.mark.parametrize(
    ("content", "placed"),
    [
        ("user", "user"),  # the role name the template writes just before it
        ("a\n", "a"),  # a letter of <start_of_turn>, trimmed of its newline
        ("model", "model"),  # the role name the template writes just after it
        ("t", "t"),  # a letter of both special tokens
    ],
)
def test_a_message_equal_to_template_text_is_placed_where_the_message_is(tokenizer, content, placed) -> None:
    text, forced = forced_positions_of(tokenizer, [{"role": "user", "content": content}])
    expected_text, expected_forced = expected_forced_positions(one_user_turn(placed))
    assert text == expected_text
    assert forced == expected_forced


def test_a_repeated_message_is_placed_in_each_of_its_turns(tokenizer) -> None:
    messages = [
        {"role": "user", "content": "hi"},
        {"role": "assistant", "content": "hi"},
        {"role": "user", "content": "hi"},
    ]
    text, forced = forced_positions_of(tokenizer, messages)
    expected_text, expected_forced = expected_forced_positions(
        [
            (TEMPLATE, f"{BOS}{START}user\n"),
            (MESSAGE, "hi"),
            (TEMPLATE, f"{END}\n{START}model\n"),
            (MESSAGE, "hi"),
            (TEMPLATE, f"{END}\n{START}user\n"),
            (MESSAGE, "hi"),
            (TEMPLATE, f"{END}\n{START}model\n"),
        ]
    )
    assert text == expected_text
    assert forced == expected_forced


def test_an_empty_message_leaves_every_position_but_the_last_forced(tokenizer) -> None:
    messages = [{"role": "user", "content": ""}]
    text, forced = forced_positions_of(tokenizer, messages)
    expected_text, expected_forced = expected_forced_positions(one_user_turn(""))
    assert text == expected_text
    assert forced == expected_forced
    assert spans_of(tokenizer, messages) == [(len(f"{BOS}{START}user\n"),) * 2]


def test_a_token_that_mixes_message_and_template_text_counts_as_the_message() -> None:
    # "ab" is a message in "abxy"; the token at characters 1-3 holds "b" and the template's "x".
    offsets = ((0, 1), (1, 3), (3, 4))
    assert find_template_forced_positions(offsets, [(0, 2)]) == frozenset({1})


def test_a_message_the_template_does_not_write_as_it_is_is_refused() -> None:
    _, sentinels = sentinel_messages([{"role": "user", "content": "hello"}])
    with pytest.raises(ValueError, match="didn't write the message"):
        message_spans("<bos>user\ngoodbye", f"<bos>user\n{sentinels[0]}", sentinels, ["hello"])


def test_a_template_that_drops_or_repeats_a_message_is_refused() -> None:
    _, sentinels = sentinel_messages([{"role": "user", "content": "hello"}])
    with pytest.raises(ValueError, match="exactly once"):
        message_spans("<bos>user\n", "<bos>user\n", sentinels, ["hello"])
    with pytest.raises(ValueError, match="exactly once"):
        message_spans("hellohello", sentinels[0] * 2, sentinels, ["hello"])


def test_a_template_that_writes_the_messages_in_another_order_is_refused() -> None:
    messages = [{"role": "user", "content": "first"}, {"role": "assistant", "content": "second"}]
    _, sentinels = sentinel_messages(messages)
    swapped = f"<bos>{sentinels[1]}|{sentinels[0]}"
    with pytest.raises(ValueError, match="wrote message 1 before message 0"):
        message_spans("<bos>second|first", swapped, sentinels, ["first", "second"])


def test_content_that_is_not_text_is_refused() -> None:
    with pytest.raises(ValueError, match="isn't text"):
        sentinel_messages([{"role": "user", "content": [{"type": "image"}]}])
