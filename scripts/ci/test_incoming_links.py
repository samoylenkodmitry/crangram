"""Check the application metadata consumed by the package builders."""

import plistlib
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

from scripts.release.check_android_links import ANDROID, check
from scripts.release.check_linux_links import check as check_linux

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / "platform/android/app/src/main/AndroidManifest.xml"


class IncomingLinks(unittest.TestCase):
    def test_linux_opens_one_telegram_url_without_claiming_web_links(self):
        check_linux(ROOT / "platform/linux/dev.cranpose.crangram.desktop")

    def test_apple_opens_telegram_urls_without_claiming_browser_schemes(self):
        for path in ("ios/Info.plist", "platform/macos/Info.plist"):
            with self.subTest(path=path):
                info = plistlib.loads((ROOT / path).read_bytes())
                schemes = {
                    scheme
                    for item in info.get("CFBundleURLTypes", [])
                    for scheme in item["CFBundleURLSchemes"]
                }
                self.assertIn("tg", schemes)
                self.assertTrue(schemes.isdisjoint({"http", "https", "crangram"}))

    def test_android_separates_web_hosts_from_the_telegram_scheme(self):
        check(ET.parse(MANIFEST).getroot(), packaged=False)

    def test_unexported_activity_cannot_handle_external_links(self):
        manifest = ET.parse(MANIFEST).getroot()
        manifest.find("application/activity").set(ANDROID + "exported", "false")
        with self.assertRaisesRegex(ValueError, "cannot receive"):
            check(manifest)

    def test_missing_web_host_must_not_capture_every_browser_link(self):
        manifest = ET.parse(MANIFEST).getroot()
        for item in manifest.findall("application/activity/intent-filter/data"):
            item.attrib.pop(ANDROID + "host", None)
        with self.assertRaisesRegex(ValueError, "intent routes"):
            check(manifest, packaged=False)
