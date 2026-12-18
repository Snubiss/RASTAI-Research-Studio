"""The parity prompt set (spike 01, ported from spike/src/rastai_spike/prompts.py): short, chat, code and long.

- short, code: the begin-of-text token and the text, as the spike encoded them.
- chat: one user turn rendered by the tokenizer's chat template with the generation prompt, which writes the spike's
  chat text exactly; template_forced.py finds the positions the template forces, and the criteria skip them.
- long: real prose from our own spec, cut to LONG_PROMPT_TOKEN_COUNT tokens or the config's context length if that
  is shorter, and refused if it doesn't cross the config's sliding window three times, so sliding and full layers
  (and a ring cache's wrap) both get exercised.

The same functions serve the tiny configs in CI, with the tiny tokenizer of fixtures/parity/ (its ids fit a
vocabulary of 96), and a real model folder on the GPU runner (M2-10), with the model's own tokenizer and template.
The config is read for three fields only, under their Hugging Face names, so a family needs nothing else here.
"""

from dataclasses import dataclass, field
from pathlib import Path

from hf_reference import begin_text_id, encode_text, load_reference_tokenizer, render_chat
from template_forced import find_template_forced_positions, message_spans, sentinel_messages

# This file sits in tests/parity/.
REPO_ROOT = Path(__file__).resolve().parents[2]
# The tiny tokenizer and Gemma 3's chat template for the random-weight configs (fixtures/parity/README.md).
TINY_TOKENIZER_FOLDER = REPO_ROOT / "fixtures" / "parity"
SPEC_FILE = REPO_ROOT / "docs" / "spec" / "rastai_spec_v5.md"

SHORT_PROMPT_NAME = "short"
CHAT_PROMPT_NAME = "chat"
CODE_PROMPT_NAME = "code"
LONG_PROMPT_NAME = "long"
SHORT_PROMPT = "The capital of France is"
CHAT_MESSAGES = [{"role": "user", "content": "Explain in two sentences why the sky is blue."}]
CODE_PROMPT = 'def fibonacci(n):\n    """Return the nth Fibonacci number."""\n'
# (spike 01) 1600 tokens cross Gemma 3's 512-token window three times.
LONG_PROMPT_TOKEN_COUNT = 1600
WINDOW_CROSSINGS = 3

# The config.json fields read, under their Hugging Face names.
VOCABULARY_SIZE_KEY = "vocab_size"
CONTEXT_LENGTH_KEY = "max_position_embeddings"
SLIDING_WINDOW_KEY = "sliding_window"


@dataclass(frozen=True)
class ParityPrompt:
    """One prompt's token ids and the positions the criteria skip (template-forced; empty for plain text)."""

    name: str
    token_ids: tuple[int, ...]
    forced_positions: frozenset[int] = field(default_factory=frozenset)


def scored_positions(prompt: ParityPrompt) -> list[int]:
    """The positions whose logits the criteria compare: every position not forced by the template."""
    return [position for position in range(len(prompt.token_ids)) if position not in prompt.forced_positions]


def long_prompt_length(config: dict) -> int:
    """LONG_PROMPT_TOKEN_COUNT, or the config's context length when that is shorter. A config with a sliding window
    must leave room to cross it WINDOW_CROSSINGS times."""
    length = min(LONG_PROMPT_TOKEN_COUNT, config[CONTEXT_LENGTH_KEY])
    window = config.get(SLIDING_WINDOW_KEY)
    if window is not None and length <= WINDOW_CROSSINGS * window:
        raise ValueError(
            f"a long prompt of {length} tokens doesn't cross the sliding window of {window} {WINDOW_CROSSINGS} times"
        )
    return length


def plain_prompt(tokenizer, name: str, text: str) -> ParityPrompt:
    token_ids = [begin_text_id(tokenizer)] + encode_text(tokenizer, text)
    return ParityPrompt(name=name, token_ids=tuple(token_ids))


def chat_prompt(tokenizer, name: str, messages: list[dict]) -> ParityPrompt:
    """The conversation rendered by the chat template, with the positions the template forces: it is rendered a
    second time with sentinels in place of the contents, so each message is placed by the template's own text
    around it (template_forced.py)."""
    rendered = render_chat(tokenizer, messages)
    replaced, sentinels = sentinel_messages(messages)
    sentinel_text = render_chat(tokenizer, replaced).text
    contents = [message["content"] for message in messages]
    spans = message_spans(rendered.text, sentinel_text, sentinels, contents)
    forced = find_template_forced_positions(rendered.offsets, spans)
    return ParityPrompt(name=name, token_ids=rendered.token_ids, forced_positions=forced)


def long_prompt(tokenizer, config: dict, spec_file: Path) -> ParityPrompt:
    prompt = plain_prompt(tokenizer, LONG_PROMPT_NAME, spec_file.read_text(encoding="utf-8"))
    length = long_prompt_length(config)
    if len(prompt.token_ids) < length:
        raise ValueError(f"{spec_file} gives {len(prompt.token_ids)} tokens, fewer than the {length} needed")
    return ParityPrompt(name=LONG_PROMPT_NAME, token_ids=prompt.token_ids[:length])


def check_prompt_fits(prompt: ParityPrompt, config: dict) -> None:
    """Every token id is in the config's vocabulary and the prompt fits its context."""
    if len(prompt.token_ids) > config[CONTEXT_LENGTH_KEY]:
        raise ValueError(
            f"prompt {prompt.name!r} has {len(prompt.token_ids)} tokens, more than the config's"
            f" {config[CONTEXT_LENGTH_KEY]}"
        )
    largest_id = max(prompt.token_ids)
    if largest_id >= config[VOCABULARY_SIZE_KEY]:
        raise ValueError(
            f"prompt {prompt.name!r} holds token id {largest_id}, outside the config's vocabulary of"
            f" {config[VOCABULARY_SIZE_KEY]}"
        )


def build_parity_prompts(
    config: dict, tokenizer_folder: Path = TINY_TOKENIZER_FOLDER, spec_file: Path = SPEC_FILE
) -> list[ParityPrompt]:
    """The four prompts for a model of `config` (its config.json as a dict), in the spike's order."""
    tokenizer = load_reference_tokenizer(tokenizer_folder)
    prompts = [
        plain_prompt(tokenizer, SHORT_PROMPT_NAME, SHORT_PROMPT),
        chat_prompt(tokenizer, CHAT_PROMPT_NAME, CHAT_MESSAGES),
        plain_prompt(tokenizer, CODE_PROMPT_NAME, CODE_PROMPT),
        long_prompt(tokenizer, config, spec_file),
    ]
    for prompt in prompts:
        check_prompt_fits(prompt, config)
    return prompts
