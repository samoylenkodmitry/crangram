"""Regenerate the offline exponent table from Telegram's payment metadata.

Run python3 scripts/telegram_currencies.py from the repository root.
"""
import json
from pathlib import Path
from urllib.request import urlopen

SOURCE = "https://core.telegram.org/bots/payments/currencies.json"
DESTINATION = Path("schemas/currency_exponents.tsv")


def write_table(currencies):
    lines = []
    for code, metadata in sorted(currencies.items()):
        exp = metadata["exp"]
        if (code != metadata["code"] or len(code) != 3 or not code.isascii()
                or not code.isalpha() or not code.isupper() or type(exp) is not int
                or not 0 <= exp <= 18):
            raise ValueError(f"Invalid currency metadata for {code!r}")
        lines.append(f"{code}\t{exp}\n")
    if not lines:
        raise ValueError("Empty currency list")
    DESTINATION.write_text("".join(lines), encoding="ascii")


if __name__ == "__main__":
    with urlopen(SOURCE, timeout=30) as response:
        write_table(json.load(response))
