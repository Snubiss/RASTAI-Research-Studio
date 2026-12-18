"""ModelError: the one error class of rastai_models (layout python.md section 1.4 rule 5), and `shown_text`, how its
messages show an untrusted string."""

import json

from rastai_formats import FormatsValidationError

# An untrusted string shown in a message (a config value, a file name) is cut to this many characters: a message must
# stay readable.
MAX_SHOWN_CHARACTERS = 64


class ModelError(Exception):
    """A model problem the user can fix. `code` is a catalog code; the worker edge turns the error into a Diagnostic
    with that code and `message`.

    Most codes are RRS-M ones. A weight file the rastai_formats wheel refused keeps the wheel's own code (an RRS-E60xx
    for a safetensors header), so a file reads the same whether Rust or Python opened it."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(f"{code}: {message}")
        self.code = code
        self.message = message


def shown_text(text: str) -> str:
    """An untrusted string as a message shows it: quoted with its control characters escaped (repr), and cut."""
    if len(text) > MAX_SHOWN_CHARACTERS:
        return repr(text[:MAX_SHOWN_CHARACTERS]) + "..."
    return repr(text)


def shown_path(path: object) -> str:
    """A path as a message shows it: whole, so it stays findable, with each control character escaped (as repr would
    write it) so a hostile folder name can't rewrite the terminal or the log line it lands in."""
    return "".join(character if character.isprintable() else repr(character)[1:-1] for character in str(path))


def model_error_from_refusal(error: FormatsValidationError, file_name: str) -> ModelError:
    """The wheel's refusal as a ModelError with the same code and message. Its path is a JSON pointer into the
    header (`#/a/shape`) or empty, so the file's name goes in front of it."""
    first_problem = json.loads(error.args[0])[0]
    place = file_name + first_problem["path"]
    return ModelError(first_problem["code"], f"{place}: {first_problem['message']}")
