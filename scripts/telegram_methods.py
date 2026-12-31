"""List explicit API function references in CranGram Rust source.

Run python3 scripts/telegram_methods.py [--details] from a checkout.
This is a lexical inventory. It does not measure working Telegram features.
"""

import argparse
import collections
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
METHOD = re.compile(r"^((?:[a-zA-Z0-9_]+\.)?[a-zA-Z0-9_]+)#[0-9a-f]+\b", re.M)
PATH = re.compile(r"\bfunctions::(?:([a-z]\w*)::)?([A-Z]\w*|\{[^{}]+\})")
MODULE = re.compile(r"\bfunctions::([a-z]\w*)\s*(?=[,;}])")


def schema():
    source = (ROOT / "schemas/api.tl").read_text(encoding="utf-8")
    layer = re.search(r"^// LAYER (\d+)", source, re.M)[1]
    functions = source.split("---functions---", 1)[1].split("---types---", 1)[0]
    return layer, METHOD.findall(functions)


def references():
    # Direct paths, grouped imports, and local namespace imports such as
    # "use ...functions::messages" followed by "messages::GetScheduledHistory".
    for folder in ("apps", "crates"):
        for file in (ROOT / folder).glob("*/src/**/*.rs"):
            code = file.read_text(encoding="utf-8")
            code = re.sub(r"(?m)^\s*//.*$", "", code)
            modules = set(MODULE.findall(code))
            for namespace, names in PATH.findall(code):
                if not namespace and names.startswith("{"):
                    modules.update(re.findall(r"(?:^|[,{])\s*([a-z]\w*)\s*(?=[,}])", names))
                for name in re.findall(r"(?:^|[,{])\s*([A-Z]\w*)", names):
                    yield namespace, name
            for namespace in modules:
                for name in re.findall(rf"\b{namespace}::([A-Z]\w*)", code):
                    yield namespace, name


def key(namespace, name):
    return namespace.lower(), name.replace("_", "").lower()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--details", action="store_true", help="list method names")
    args = parser.parse_args()
    layer, methods = schema()
    used = {key(space, name) for space, name in references()}
    groups = collections.defaultdict(list)
    for method in methods:
        space, _, name = method.rpartition(".")
        groups[key(space, name) in used, space or "root"].append(name)

    print(f"Layer {layer} · {len(methods)} declarations")
    for found, label in [(True, "with a source reference"), (False, "without a source reference")]:
        areas = sorted((ns, names) for (hit, ns), names in groups.items() if hit == found)
        print(f"{sum(len(names) for _, names in areas)} {label}")
        if args.details:
            for namespace, names in areas:
                print(f"\n**{namespace}** ({len(names)})\n")
                print(", ".join(names))
            print()


if __name__ == "__main__":
    main()
