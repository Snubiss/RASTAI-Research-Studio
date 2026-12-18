"""Finds the positions of a chat prompt whose next token the chat template forces (spec §17, spike 01b).

Spike 01b traced its one bf16 failure to such a position: inside `<start_of_turn>model`, the next token is fixed by
the template, the model's top two guesses there were two junk tokens 0.8 logits apart, and a fast attention kernel's
summation order flipped them. The parity criteria skip these positions (layout python.md 12).

The rule. Position p holds the logits that predict token p + 1, so p is template-forced when token p + 1 was written
by the template rather than taken from a message. A token is a message's when any of its characters lies inside
that message's text as the template placed it; a token made only of template text (a turn marker, a role name, the
newline after it, `<bos>`) is the template's. A token that mixes both is counted as the message's, so a position is
skipped only when the template alone decides what follows. The last position is never forced: what follows it is
the model's own reply.

Each message's text is found in the rendered prompt in message order, as the template trims it (Gemma 3's template
writes `content | trim`). A message whose text the template doesn't write as it is (an image item, a rewritten
content) is refused with a ValueError rather than guessed at.
"""


def message_spans(rendered_text: str, message_contents: list[str]) -> list[tuple[int, int]]:
    """The (start, end) character span of each message's trimmed text in the rendered prompt, found in order."""
    spans = []
    search_from = 0
    for content in message_contents:
        placed = content.strip()
        if not placed:
            continue
        start = rendered_text.find(placed, search_from)
        if start < 0:
            raise ValueError(f"the template didn't write the message {placed[:40]!r} as it is")
        spans.append((start, start + len(placed)))
        search_from = start + len(placed)
    return spans


def token_is_from_a_message(offset: tuple[int, int], spans: list[tuple[int, int]]) -> bool:
    token_start, token_end = offset
    return any(token_start < span_end and span_start < token_end for span_start, span_end in spans)


def find_template_forced_positions(
    rendered_text: str, offsets: tuple[tuple[int, int], ...], message_contents: list[str]
) -> frozenset[int]:
    """The positions whose next token the template wrote. `offsets` holds each token's character span in
    `rendered_text` (hf_reference.RenderedChat), `message_contents` each message's content in order."""
    spans = message_spans(rendered_text, message_contents)
    forced = set()
    for position in range(len(offsets) - 1):
        if not token_is_from_a_message(offsets[position + 1], spans):
            forced.add(position)
    return frozenset(forced)
