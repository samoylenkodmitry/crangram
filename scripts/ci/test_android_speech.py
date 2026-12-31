"""Exercise the release check with the XML format from apkanalyzer."""

import subprocess
import sys
import unittest
from pathlib import Path

CHECK = Path(__file__).resolve().parents[1] / "release" / "check_android_speech.py"
RECORD = '<uses-permission android:name="android.permission.RECORD_AUDIO"/>'
ACTION = '<action android:name="android.speech.RecognitionService"/>'


class AndroidVoiceSearch(unittest.TestCase):
    def verify(self, declarations):
        manifest = (
            '<manifest xmlns:android="http://schemas.android.com/apk/res/android">'
            f"{declarations}</manifest>"
        )
        return subprocess.run(
            [sys.executable, CHECK], input=manifest, text=True, capture_output=True
        )

    def test_service_discovery_and_audio_permission(self):
        result = self.verify(f"{RECORD}<queries><intent>{ACTION}</intent></queries>")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_missing_microphone_permission(self):
        result = self.verify(f"<queries><intent>{ACTION}</intent></queries>")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("RECORD_AUDIO", result.stderr)

    def test_missing_or_unusable_query(self):
        for declaration in (
            "",
            f"<application><intent-filter>{ACTION}</intent-filter></application>",
            f'<queries><intent>{ACTION}<data android:scheme="https"/></intent></queries>',
            f'<queries><intent>{ACTION}<category android:name="org.example"/></intent></queries>',
        ):
            with self.subTest(declaration=declaration):
                result = self.verify(RECORD + declaration)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("RecognitionService", result.stderr)
