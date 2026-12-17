"""rastai_models: the Inspectable runtime (layout python.md section 2). M1-34 landed the safetensors I/O; M1-35 adds
the ModelSpec compiler and the TextCNN blocks; M2-02 adds the observation contract, the forward context, the attention
kernels and the model traits; M2-04 adds the KV caches."""

from rastai_models.caches.cache_set import CacheSet, build_caches
from rastai_models.caches.kv_cache import KeyValueCache, KeyValueView
from rastai_models.caches.ring_cache import RingKeyValueCache
from rastai_models.compiler.compile import compile_model
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.weights import BindReport, bind_weights, init_weights
from rastai_models.errors import ModelError
from rastai_models.forward_context import ForwardContext
from rastai_models.io.safetensors_reader import SafetensorsFile
from rastai_models.io.safetensors_writer import sync_folder, write_safetensors
from rastai_models.model_traits import ModelTraits, model_traits_of
from rastai_models.observation import DecodeReadout, PointHook

__all__ = [
    "BindReport",
    "CacheSet",
    "CompiledModel",
    "DecodeReadout",
    "ForwardContext",
    "KeyValueCache",
    "KeyValueView",
    "ModelError",
    "ModelTraits",
    "PointHook",
    "RingKeyValueCache",
    "SafetensorsFile",
    "bind_weights",
    "build_caches",
    "compile_model",
    "init_weights",
    "model_traits_of",
    "sync_folder",
    "write_safetensors",
]
