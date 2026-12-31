"""Verify Telegram link handling in the final Android manifest from apkanalyzer."""

import sys
from xml.etree import ElementTree

ANDROID = "{http://schemas.android.com/apk/res/android}"
HOSTS = {"t.me", "www.t.me", "telegram.me", "www.telegram.me", "telegram.dog"}
ACTIVITY = "dev.cranpose.android.CranposeActivity"


def check(manifest: ElementTree.Element, *, packaged: bool = True) -> None:
    """Require separate intent filters so a web host cannot restrict the native scheme."""
    routes = set()
    for activity in manifest.findall("application/activity"):
        if activity.get(ANDROID + "name") != ACTIVITY:
            continue
        if packaged and activity.get(ANDROID + "exported") != "true":
            raise ValueError("CranposeActivity cannot receive links from other applications")
        for intent in activity.findall("intent-filter"):
            actions = {a.get(ANDROID + "name") for a in intent.findall("action")}
            if "android.intent.action.VIEW" not in actions:
                continue
            categories = {c.get(ANDROID + "name") for c in intent.findall("category")}
            if not {"android.intent.category.DEFAULT", "android.intent.category.BROWSABLE"} <= categories:
                raise ValueError("Telegram links require DEFAULT and BROWSABLE")
            data = intent.findall("data")
            schemes = {item.get(ANDROID + "scheme") for item in data} - {None}
            hosts = {item.get(ANDROID + "host") for item in data} - {None}
            # Android combines all data declarations within a filter.
            routes.update((scheme, host) for scheme in schemes for host in hosts or {None})
    expected = {(scheme, host) for scheme in ("http", "https") for host in HOSTS}
    expected.add(("tg", None))
    if routes != expected:
        raise ValueError(f"Unexpected Telegram intent routes. Missing {expected - routes}, extra {routes - expected}")


if __name__ == "__main__":
    check(ElementTree.parse(sys.stdin.buffer).getroot())
