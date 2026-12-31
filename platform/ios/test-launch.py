"""Exercise an installed CranGram simulator bundle through Cranpose's iOS robot."""

import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def cranpose_root():
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1",
         "--filter-platform", "aarch64-apple-ios-sim"], cwd=ROOT
    )
    manifest = next(pkg["manifest_path"] for pkg in json.loads(metadata)["packages"]
                    if pkg["name"] == "cranpose")
    return Path(manifest).parents[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="CranGram.app for the iOS simulator")
    parser.add_argument("--telegram-link", action="store_true", help="Launch through a timed post URL")
    args = parser.parse_args()
    app = args.app.resolve(strict=True)
    source = cranpose_root()
    spec = importlib.util.spec_from_file_location(
        "ios_robot", source / "scripts/a11y/ios_robot.py"
    )
    robot = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(robot)
    test_class = "CranGramLinkLaunchTests" if args.telegram_link else "CranGramLaunchTests"
    suite = robot.SUITES["touch"]._replace(test_class=test_class, loses_the_gpu=False)
    target = ROOT / "target"
    target.mkdir(exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="ios-launch-", dir=target))
    print(f"XCTest results in {output}", flush=True)
    with tempfile.TemporaryDirectory(dir=robot.SCRATCH_ROOT) as folder:
        workspace = Path(folder)
        project = Path("apps/liquid-reference")
        # Reuse the pinned XCTest runner in isolation from Cargo and existing simulators.
        shutil.copytree(source / project, workspace / project)
        shutil.copyfile(ROOT / "platform/ios/tests/CranGramLaunchTests.swift",
                        workspace / project / "LiquidReferenceTests/AccessibilityRobotTests.swift")
        simulator = robot.Simulator(workspace / "simulator", suite)
        try:
            simulator.create()
            robot.prepare(simulator, app, {})
            os.chdir(workspace)
            result, summary = robot.run_tests(simulator, output, 1)
            print(json.dumps(summary, indent=2))
            result.check_returncode()
            if summary.get("passedTests") != 1 or summary.get("totalTestCount") != 1:
                raise SystemExit("The CranGram launch test did not run successfully.")
        finally:
            os.chdir(ROOT)
            simulator.delete()


if __name__ == "__main__":
    main()
