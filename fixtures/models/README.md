# Model fixtures

One folder per model family or design template (contracts §12.5 and §15.8). Each holds `expected_counts.json`: the parameter counts of the compiled model, which the Python compiler (`python/rastai_models/tests/test_compile.py`) and Rust live stats (`crates/rastai-server/tests/modelspec_stats.rs`, M6-E02) both check, so neither side's count is the other's reference (contracts §2.4 rule 10). Tiny random-weight configs for the HF families (M2) join here; their weights are generated at test time and never committed.

## `expected_counts.json`

```json
{
  "design": "templates/designs/textcnn.rrsmodel",
  "parameter_count": 3290692,
  "trainable_parameter_count": 3290692,
  "node_parameter_counts": { "embedding": 3200000, "conv_1": 24640 }
}
```

- `design` is the ModelSpec it counts, relative to the repository root.
- `parameter_count` is every value the model holds, biases included; `trainable_parameter_count` leaves out the nodes whose `train_mode` is `freeze` or `lora` (their base weights are frozen).
- `node_parameter_counts` gives each graph node's count, every node listed; they add up to `parameter_count`.

## Where the numbers come from

| Folder | Counts |
|---|---|
| `textcnn/` | the TextCNN template `templates/designs/textcnn.rrsmodel`: the sum of each node's count in its `fixtures/ops/<op>.json` case (embedding 25,000 × 128; five `conv1d` of 64 filters with kernels 3, 4, 5, 4, 3 and biases; a classifier head of 64 × 4 plus 4 biases), 3,290,692 in all, the figure contracts §15.8 gives the template |
| `gemma3/` | the Gemma 3 text family's spec for `gemma3/config.json` (M2-06), which has `config` in place of `design`: a tiny config of 8 layers in Gemma 3's pattern of 6 (sliding layers 0–4, 6 and 7, layer 5 full), vocabulary 96, hidden size 32, 4 query and 2 key and value heads of 16, a feed-forward of 64. Embedding 96 × 32 = 3,072 (tied, so the unembedding adds none); each layer 12,448: four norms of 32, attention 6,176 (query 32 × 64, key and value 32 × 32 each, output 64 × 32, query and key norms 16 each) and a gated feed-forward of 3 × 32 × 64; the final norm 32. 102,688 in all. The weights are drawn at test time from a seed (`tests/test_families.py`) |
| `llama/llama2/` | the Llama family's spec for `llama/llama2/config.json` (M2-07), Llama 2 style: 3 layers, vocabulary 96, hidden size 32, 4 query and 4 key and value heads of 8 (no `head_dim`: hidden size / heads), a feed-forward of 88, an untied `lm_head`, `rope_theta` 10000 and no scaling, `rms_norm_eps` 1e-5. Embedding 96 × 32 = 3,072; each layer 12,608: two norms of 32, attention 4,096 (query, key, value and output 32 × 32 each) and a gated feed-forward of 3 × 32 × 88 = 8,448; the final norm 32; the unembedding 96 × 32 = 3,072. 44,000 in all |
| `llama/llama3_2/` | the Llama family's spec for `llama/llama3_2/config.json` (M2-07), Llama 3.2 style: 4 layers, vocabulary 96, hidden size 32, 4 query and 2 key and value heads of 16 (`head_dim` 16, wider than hidden size / heads), a feed-forward of 64, tied embeddings, `rope_theta` 500000 with Llama 3.2's `llama3` scaling (factor 32, low and high frequency factors 1 and 4, trained length 8192), `rms_norm_eps` 1e-5. Embedding 3,072 (tied, so the unembedding adds none); each layer 12,352: two norms of 32, attention 6,144 (query 32 × 64, key and value 32 × 32 each, output 64 × 32) and a gated feed-forward of 3 × 32 × 64 = 6,144; the final norm 32. 52,512 in all. The weights of both are drawn at test time from a seed (`tests/test_llama.py`) |

The file is written once from those sizes and then checked against the real modules by `test_compile.py`, never regenerated from the compiler, so a compiler that miscounts fails the test instead of rewriting its own answer.

## `rope_parameters/config.json` (#343)

Beside each HF family's tiny config (`gemma3/`, `llama/llama2/`, `llama/llama3_2/`), `rope_parameters/config.json` is the same config as transformers 5.17.0 (the version `python/envs/cpu/uv.lock` pins) writes it with `save_pretrained`, formatted by prettier: the newer `rope_parameters` layout and `dtype`, without `rope_theta`, `rope_scaling`, `rope_local_base_freq` or `torch_dtype`. The family unit tests read it to check that both layouts build the same spec; `tests/parity/test_rope_parameters_parity.py` checks that it is exactly what the pinned transformers writes, so a version that writes something else fails there. It has no `expected_counts.json`: it builds its folder's spec.

To write one again (after a deliberate transformers upgrade, with the parity test's failure as the reason), from `tests/parity/` with the cpu environment's Python, then format it:

```
../../.dev/envs/cpu/bin/python -c "from pathlib import Path; from hf_reference import save_reference_config; save_reference_config(Path('../../fixtures/models/gemma3'), Path('../../fixtures/models/gemma3/rope_parameters'))"
pnpm exec prettier --write ../../fixtures/models/gemma3/rope_parameters/config.json
```

(and the same for `llama/llama2` and `llama/llama3_2`).
