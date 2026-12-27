#!/usr/bin/env python3
"""Write the workspace release version and build number into an Apple Info.plist."""
import os
import pathlib
import plistlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]


def release_version() -> str:
    env_ver = os.environ.get("CRANGRAM_VERSION", "").lstrip("v").strip()
    if env_ver:
        return env_ver
    ref = os.environ.get("GITHUB_REF_NAME", "").lstrip("v").strip()
    if re.fullmatch(r"\d+\.\d+\.\d+", ref):
        return ref
    cargo_toml = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'(?m)^\s*version\s*=\s*"(\d+\.\d+\.\d+)"', cargo_toml)
    if not match:
        raise ValueError("Could not read workspace version from Cargo.toml")
    return match.group(1)


def stamp(path: str, version: str, build: str) -> None:
    if not build.isdecimal() or int(build) < 1:
        raise ValueError("CRANGRAM_BUILD_NUMBER must be a positive integer")
    plist_path = pathlib.Path(path)
    data = plistlib.loads(plist_path.read_bytes())
    data["CFBundleShortVersionString"] = version
    data["CFBundleVersion"] = build
    plist_path.write_bytes(plistlib.dumps(data))


if __name__ == "__main__":
    build = os.environ.get("CRANGRAM_BUILD_NUMBER") or os.environ.get("GITHUB_RUN_NUMBER") or "1"
    stamp(sys.argv[1], release_version(), build)
