"""The key-value caches (layout python.md sections 2.1 and 2.3): a preallocated cache per full attention layer, a ring
of window-sized slots per sliding layer, and build_caches, which picks one per layer from the model's traits. Import
the public names from rastai_models."""
