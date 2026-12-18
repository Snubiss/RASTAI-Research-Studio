# Llama tiny configs

Two random-weight configs for the Llama family (`python/rastai_models/rastai_models/families/llama.py`, M2-07). Each folder holds a `config.json` in Hugging Face's layout and the `expected_counts.json` its spec must compile to; `../README.md` works the counts out from the sizes. The weights are drawn from a seed at test time and written under HF names with our own safetensors writer (`tests/test_llama.py`); nothing binary is checked in.

| Folder | Shape of | What it exercises |
|---|---|---|
| `llama2/` | Llama 2 7B's config, shrunk | an untied `lm_head`; `rope_theta` 10000 with `rope_scaling` null; `num_key_value_heads` equal to the head count (the `mha` variant); no `head_dim`, so heads are hidden size / heads = 8 wide, and 8 ** -0.5 isn't a power of two, which tells multiplying the scores by it from dividing by √8; `rms_norm_eps` 1e-5, not the op's default |
| `llama3_2/` | Llama 3.2 1B's config, shrunk | tied embeddings; `rope_theta` 500000 with Llama 3.2's own `llama3` scaling (factor 32, frequency factors 1 and 4, trained length 8192), which with heads of 16 puts 4 frequencies in the kept band, 1 in the blended band and 3 in the divided band; 2 key and value heads for 4 query heads (the `gqa` variant); a `head_dim` that differs from hidden size / heads |

Each folder's `rope_parameters/config.json` is its config as transformers 5.17.0's `save_pretrained` writes it (`../README.md`, #343): Llama 2's RoPE as `rope_parameters` `{rope_type: default, rope_theta: 10000}`, Llama 3.2's as one `llama3` object with `rope_theta` beside the scaling numbers, `dtype` in place of `torch_dtype`, and a few keys the family doesn't read (`head_dim` 8 for Llama 2, `mlp_bias`, `pad_token_id`).

The other fields (token ids, `initializer_range`, `use_cache`, `architectures`) are copied in the shape of the published configs and are not read.

For the parity harness (M2-08): our eager attention kernel stacks the query heads that share a key and value head instead of repeating the key and value heads as transformers' `repeat_kv` does. The tests here are bit-equal on the CPU, but matmuls of other shapes promise no summation order across sizes or devices, and transformers runs SDPA by default, not eager.
