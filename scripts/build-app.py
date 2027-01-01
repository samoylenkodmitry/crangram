"""Produce one development artifact within the shared one-minute budget."""

import argparse
import os
from pathlib import Path
import signal
import subprocess
import sys
import time


def main():
    deadline = time.monotonic() + 60
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("desktop", "android", "ios", "ios-sim"))
    platform = parser.parse_args().platform
    root = Path(__file__).resolve().parents[1]
    env = os.environ.copy()
    env["CARGO_INCREMENTAL"] = "1"
    env["CARGO_NET_OFFLINE"] = "true"
    if platform == "android":
        # Cargo's lib default also emits a static archive for iOS and a desktop rlib.
        command = ["cargo", "rustc", "--locked", "-p", "crangram-app", "--lib",
                   "--crate-type", "cdylib", "--target", "aarch64-linux-android",
                   "--no-default-features", "--features", "android"]
    elif platform.startswith("ios"):
        target = "aarch64-apple-" + platform
        command = ["bash", "platform/ios/build-app.sh", target]
        env["PROFILE"] = "debug"
    else:
        command = ["cargo", "build", "--locked", "-p", "crangram-app", "--bin", "crangram"]

    process = subprocess.Popen(command, cwd=root, env=env, start_new_session=os.name == "posix")
    try:
        return process.wait(timeout=max(0, deadline - time.monotonic()))
    except (subprocess.TimeoutExpired, KeyboardInterrupt) as exc:
        if os.name == "posix":
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        else:
            subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"], check=False)
        process.wait()
        if isinstance(exc, KeyboardInterrupt):
            return 130
        print("The one-minute limit stopped the build. No retry was started.", file=sys.stderr)
        return 124


if __name__ == "__main__":
    sys.exit(main())
