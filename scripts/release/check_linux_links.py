"""Launch the packaged desktop entry with a temporary receiver on Linux."""

import configparser
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit


def check(entry: Path) -> None:
    desktop = configparser.ConfigParser(interpolation=None)
    desktop.read(entry, encoding="utf-8")
    app = desktop["Desktop Entry"]
    if app.get("MimeType") != "x-scheme-handler/tg;":
        raise ValueError("The desktop entry must claim only Telegram links")
    if app.get("Exec") != "crangram %u":
        raise ValueError("Pass one URI directly to the Cranpose desktop launcher")


def launch(entry: Path) -> None:
    check(entry)
    subprocess.run(["desktop-file-validate", entry], check=True)
    with tempfile.TemporaryDirectory() as home:
        receiver = Path(home) / "crangram"
        receiver.write_text('#!/bin/sh\nprintf "%s\\n" "$#" "$@"\n', encoding="ascii")
        receiver.chmod(0o700)
        env = dict(os.environ, HOME=home, PATH=home + os.pathsep + os.defpath)
        for args in ([], ["tg://resolve?domain=public_test&post=45&t=1m23s"]):
            result = subprocess.run(
                ["gio", "launch", entry.resolve(), *args],
                env=env, capture_output=True, text=True, check=True, timeout=10,
            )
            # GIO may represent an empty path as "/" before the query.
            count, *received = result.stdout.splitlines()
            if count != str(len(args)) or len(received) != len(args):
                raise ValueError(f"Unexpected desktop arguments {result.stdout!r}")
            if args:
                actual = urlsplit(received[0])
                if actual.path not in ("", "/") or actual._replace(path="") != urlsplit(args[0]):
                    raise ValueError(f"Wrong Telegram URI {received[0]!r}")
    print("Verified CranGram desktop launch with and without a Telegram URI")


if __name__ == "__main__":
    launch(Path(sys.argv[1]))
