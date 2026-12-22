"""Check: unreadable sentences can be skipped by Reader.read_batch and `chibi-yomi read`."""

import contextlib
import io
import json
import tempfile

import torch

import chibi_yomi
from chibi_yomi import config as C
from chibi_yomi.cli import main as cli
from chibi_yomi.model import ChibiYomi
from chibi_yomi.text import BOUNDARIES, LAYOUT, MORAS, TOKENS


def make_checkpoint(folder):
    """A tiny model that reads every non-empty text as the one kana ア, and an empty text as nothing."""
    torch.manual_seed(0)
    config = {
        "format": C.FORMAT, "model": C.MODEL, "name": "check", "version": "0", "license": "Apache-2.0",
        "source": {}, "data": [], "d": 16, "emb": 8, "layers": 1, "slot_layers": 1, "heads": 2, "ff": 32, "k": 2,
        "max_chars": 32, "accent_layers": 1, "accent_ff": 32, "accent_max_moras": 64, "activation": "relu",
        "layer_norm_eps": 1e-5, "dropout": 0.0, "layout": LAYOUT, "chars": ["<pad>", "<unk>", "あ"],
        "tokens": TOKENS, "moras": MORAS, "boundaries": BOUNDARIES,
    }
    model = ChibiYomi.from_config(config)
    with torch.no_grad():
        model.out.weight.zero_()
        model.out.bias.zero_()
        model.out.bias[TOKENS.index("ア")] = 10.0
    C.write(folder, config, model.state_dict())


def raises(kind, call):
    try:
        call()
    except kind as error:
        return error
    raise AssertionError(f"expected {kind.__name__}")


def run_cli(*args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        cli(["read", *args])
    return out.getvalue().splitlines()


def main():
    with tempfile.TemporaryDirectory() as folder:
        make_checkpoint(folder)
        reader = chibi_yomi.load(folder)

        texts = ["あ", "", "ああ"]
        got = reader.read_batch(texts, skip_unreadable=True)
        assert len(got) == 3 and got[1] is None, got
        assert [got[0].kana, got[2].kana] == ["ア", "ア"], got
        assert got[0] == reader.read("あ")
        small = reader.read_batch(["", "あ", ""], 1, skip_unreadable=True)
        assert small[0] is None and small[1].kana == "ア" and small[2] is None, small

        # Without the flag the behaviour is as before.
        raises(chibi_yomi.NothingToRead, lambda: reader.read_batch(texts))
        raises(chibi_yomi.NothingToRead, lambda: reader.read_batch(texts, skip_unreadable=False))
        raises(chibi_yomi.NothingToRead, lambda: reader.read(""))
        # Other errors are not skipped.
        error = raises(ValueError, lambda: reader.read_batch(["あ" * 33], skip_unreadable=True))
        assert not isinstance(error, chibi_yomi.NothingToRead)

        lines = run_cli(folder, *texts, "--skip-unreadable")
        assert len(lines) == 3 and lines[1] == "null", lines
        assert [json.loads(lines[0])["kana"], json.loads(lines[2])["kana"]] == ["ア", "ア"], lines
        raises(chibi_yomi.NothingToRead, lambda: run_cli(folder, *texts))
    print("ok")


main()
