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

Where each message sits. The conversation is rendered a second time with each message's content replaced by a
sentinel (sentinel_messages), so everything outside the sentinels is the template's own text. The real render is
then read against it piece by piece: each piece of template text must come next, exactly, and between two pieces
stands the message, as it was given or trimmed (Gemma 3's template writes `content | trim`, its system prefix
untrimmed). A message's text is therefore never looked for inside the template's: a message "user" isn't the
`user` of `<start_of_turn>user`, nor "a" the `a` of `<start_of_turn>` (M2-08 review, B2). A template that doesn't
write a message's text as it is, or trimmed (an image item, a rewritten content), is refused with a ValueError
rather than guessed at.
"""

# Stands in for a message's content in the second render. Whitespace-free, so `trim` leaves it as it is, and made of
# characters no chat template writes; template_pieces checks that each one appears exactly once.
SENTINEL_FORMAT = "\u27e6rastai message {index}\u27e7"


def sentinel_messages(messages: list[dict]) -> tuple[list[dict], list[str]]:
    """The conversation with each message's content replaced by its own sentinel, and the sentinels in order."""
    replaced = []
    sentinels = []
    for index, message in enumerate(messages):
        if not isinstance(message["content"], str):
            raise ValueError(f"message {index} has content that isn't text; only text messages can be placed")
        sentinel = SENTINEL_FORMAT.format(index=index)
        replaced.append(dict(message, content=sentinel))
        sentinels.append(sentinel)
    return replaced, sentinels


def template_pieces(sentinel_text: str, sentinels: list[str]) -> list[str]:
    """The template's own text between the sentinels: one more piece than there are sentinels."""
    pieces = []
    rest = sentinel_text
    for index, sentinel in enumerate(sentinels):
        if sentinel_text.count(sentinel) != 1:
            raise ValueError(f"the template didn't write message {index} exactly once")
        if sentinel not in rest:
            raise ValueError(
                f"the template wrote message {index} before message {index - 1}; messages must keep their order"
            )
        before, rest = rest.split(sentinel, 1)
        pieces.append(before)
    pieces.append(rest)
    return pieces


def placed_message_end(rendered_text: str, start: int, content: str, next_piece: str) -> int:
    """Where the message ends in the rendered text when it starts at `start` and the template's `next_piece`
    follows it, as given or trimmed; ValueError when neither form is there."""
    for placed in (content, content.strip()):
        if rendered_text.startswith(placed + next_piece, start):
            return start + len(placed)
    raise ValueError(f"the template didn't write the message {content.strip()[:40]!r} as it is")


def message_spans(
    rendered_text: str, sentinel_text: str, sentinels: list[str], message_contents: list[str]
) -> list[tuple[int, int]]:
    """The (start, end) character span of each message's text in the rendered prompt, in message order (an empty
    message has an empty span). `sentinel_text` is the same conversation rendered with `sentinels` in place of the
    contents (sentinel_messages)."""
    pieces = template_pieces(sentinel_text, sentinels)
    if not rendered_text.startswith(pieces[0]):
        raise ValueError("the rendered prompt doesn't begin with the template's text")
    spans = []
    cursor = len(pieces[0])
    for index, content in enumerate(message_contents):
        end = placed_message_end(rendered_text, cursor, content, pieces[index + 1])
        spans.append((cursor, end))
        cursor = end + len(pieces[index + 1])
    if cursor != len(rendered_text):
        raise ValueError("the rendered prompt holds text after the template's last piece")
    return spans


def token_is_from_a_message(offset: tuple[int, int], spans: list[tuple[int, int]]) -> bool:
    token_start, token_end = offset
    return any(token_start < span_end and span_start < token_end for span_start, span_end in spans)


def find_template_forced_positions(
    offsets: tuple[tuple[int, int], ...], spans: list[tuple[int, int]]
) -> frozenset[int]:
    """The positions whose next token the template wrote. `offsets` holds each token's character span in the
    rendered prompt (hf_reference.RenderedChat), `spans` each message's (message_spans)."""
    forced = set()
    for position in range(len(offsets) - 1):
        if not token_is_from_a_message(offsets[position + 1], spans):
            forced.add(position)
    return frozenset(forced)
