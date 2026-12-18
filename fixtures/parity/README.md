# Parity fixtures

The tokenizer and chat template the parity harness (`tests/parity/`, plan M2-08) uses with the tiny random-weight configs of `fixtures/models/`. Nothing here is downloaded at test time, and huggingface.co is never reached.

| File | What | Made by |
|---|---|---|
| `tokenizer.json` | a tiny tokenizer: one token per character, Gemma's special tokens at Gemma's ids (`<pad>` 0, `<eos>` 1, `<bos>` 2, `<unk>` 3), then `<start_of_turn>` 4 and `<end_of_turn>` 5, then 85 characters (printable ASCII and the newline, less `` ` ~ ^ \| \ { } @ $ % & ``); 91 ids, so every id fits the tiny configs' vocabulary of 96. A character outside the list is `<unk>`. | `tools/fixtures/make_parity_tokenizer.py` (with the `tokenizers` package of the cpu environment); `tools/fixtures/tests/test_make_parity_tokenizer.py` checks that it writes these exact bytes |
| `tokenizer_config.json` | the special tokens and the generic tokenizer class transformers loads `tokenizer.json` with | the same script |
| `chat_template.jinja` | Gemma 3's chat template (system message folded into the first user turn, `user`/`model` turns, `<start_of_turn>`/`<end_of_turn>`, `content \| trim`, the generation prompt `<start_of_turn>model\n`) | written by hand, see below |

## Where the chat template comes from, and what that means

`chat_template.jinja` is the `chat_template` of Gemma 3's instruction-tuned checkpoints (`tokenizer_config.json` of `google/gemma-3-1b-it`, the model spike 01 measured), written out from the published template text. It was not downloaded and diffed byte for byte when it was added: this machine can't reach huggingface.co. What is checked: rendering the spike's chat prompt with it gives the spike's hand-written chat text exactly (`tests/parity/test_template_forced.py`), and a system message, trimming and alternating turns render as Gemma 3's template does. The nightly real-weight parity (M2-10) reads each model's own template from its snapshot, so a difference between this copy and the real one can't hide there; comparing the two files once there settles it.

## What the tiny tokenizer covers, and what it doesn't

- **Covers:** the prompt set's structure (a begin token, plain text, a chat turn rendered by a real chat template, a long prompt from the spec), the template-forced positions with exact character offsets, and ids inside a vocabulary of 96. A random-weight model doesn't care what an id means, so for the parity of the runtime against transformers the ids only need to be valid and varied.
- **Doesn't cover:** a real vocabulary, real merges, byte fallback, normalisation, or multi-character tokens that straddle a template boundary (each token here is one character or one whole special token). Real tokenization parity is the gateway's (`tokenizer_parity.rs`, M3-E06) and the nightly real-weight run's.
- The same tokenizer and Gemma 3's template serve every family's tiny config (Llama's too): the parity being checked is of the logits for given ids, and the template only decides which positions are skipped.
