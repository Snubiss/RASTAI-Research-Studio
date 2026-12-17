"""rastai_models: the Inspectable runtime (layout python.md section 2). M1-34 landed the safetensors I/O; M1-35 adds
the ModelSpec compiler and the TextCNN blocks; M2-02 adds the observation contract, the forward context, the attention
kernels and the model traits; M2-04 adds the KV caches; M2-05 adds block instances, loading on the meta device, sharded
weights and the HF cache lookup; M2-06 adds the Family base class, find_family and the Gemma 3 text family."""

from rastai_models.caches.cache_set import CacheSet, build_caches
from rastai_models.caches.kv_cache import KeyValueCache, KeyValueView
from rastai_models.caches.ring_cache import RingKeyValueCache
from rastai_models.compiler.compile import compile_model
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.weights import BindReport, bind_weights, init_weights
from rastai_models.errors import ModelError
from rastai_models.families.family import Family
from rastai_models.families.registry import find_family
from rastai_models.forward_context import ForwardContext
from rastai_models.hf_cache import find_snapshot, hf_cache_folder
from rastai_models.io.safetensors_reader import SafetensorsFile
from rastai_models.io.safetensors_writer import sync_folder, write_safetensors
from rastai_models.io.weight_files import close_weight_files, open_weight_files, write_weight_files
from rastai_models.loading import load_model
from rastai_models.model_traits import ModelTraits, model_traits_of
from rastai_models.observation import DecodeReadout, PointHook

__all__ = [
    "BindReport",
    "CacheSet",
    "CompiledModel",
    "DecodeReadout",
    "Family",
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
    "close_weight_files",
    "compile_model",
    "find_family",
    "find_snapshot",
    "hf_cache_folder",
    "init_weights",
    "load_model",
    "model_traits_of",
    "open_weight_files",
    "sync_folder",
    "write_safetensors",
    "write_weight_files",
]
