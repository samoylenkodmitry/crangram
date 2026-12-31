"""Check the speech declarations in the final Android manifest from apkanalyzer."""

import sys
from xml.etree import ElementTree

ANDROID_NAME = "{http://schemas.android.com/apk/res/android}name"


def check(manifest: ElementTree.Element) -> None:
    """Reject builds that cannot record audio or discover the system speech service."""
    permissions = {item.get(ANDROID_NAME) for item in manifest.findall("uses-permission")}
    if "android.permission.RECORD_AUDIO" not in permissions:
        raise ValueError("Voice search requires the RECORD_AUDIO permission")
    for intent in manifest.findall("queries/intent"):
        action = intent.find("action")
        if (
            action is not None
            and action.get(ANDROID_NAME) == "android.speech.RecognitionService"
            and intent.find("category") is None
            and intent.find("data") is None
        ):
            return
    raise ValueError("Voice search requires a RecognitionService package visibility query")


if __name__ == "__main__":
    check(ElementTree.parse(sys.stdin.buffer).getroot())
