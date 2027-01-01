"""Check the published comparison as a reader sees it, without network access."""

from collections import Counter
import re
import subprocess
import sys
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]


class ParityTable(unittest.TestCase):
    def test_readme_source_inventory(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        inventory = subprocess.check_output(
            [sys.executable, "-B", ROOT / "scripts/telegram_methods.py"], text=True
        )
        layer, total = re.search(r"Layer (\d+) · (\d+) declarations", inventory).groups()
        referenced = re.search(r"(\d+) with a source reference", inventory)[1]
        self.assertIn(f"direct references to {referenced} of {total} declarations", readme)
        self.assertIn(f"[Telegram layer {layer}](schemas/api.tl)", readme)

    def test_standard_gift_methods_appear_in_the_source_inventory(self):
        details = subprocess.check_output(
            [sys.executable, "-B", ROOT / "scripts/telegram_methods.py", "--details"], text=True
        )
        referenced = details.split("without a source reference")[0]
        payments = referenced.split("**payments**")[1].split("**")[0]
        for operation in ("getStarGifts", "checkCanSendGift", "getStarGiftAuctionState", "getStarGiftAuctionAcquiredGifts"):
            self.assertRegex(payments, rf"\b{operation}\b")

    def test_readme(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        section = readme.split("\n## Feature Parity", 1)[1].split("\n## ", 1)[0]
        intro, *areas = section.split("\n### ")
        total = int(re.search(r"(\d+) individual behaviors", intro)[1])
        statuses = {
            name: int(amount)
            for name, amount in re.findall(r"^\| ([^|]+?) \| (\d+) \|", intro, re.M)
        }
        observed = Counter()
        self.assertEqual(int(re.search(r"(\d+) areas", intro)[1]), len(areas))
        links = re.findall(r"\]\(#([^)]+)\)", intro)
        self.assertEqual(len(links), len(areas), "Check the area index")
        self.assertEqual(len(links), len(set(links)), "Duplicate area link")

        count = 0
        for area in areas:
            title = area.splitlines()[0]
            self.assertIn(re.sub(r"[^\w -]", "", title.lower()).replace(" ", "-"), links)
            table = [line for line in area.splitlines() if line.startswith("| ")]
            self.assertGreater(len(table), 2, title)
            rows = table[2:]
            summary = re.search(r"<summary>(\d+) checks?\b", area)
            if summary:
                self.assertEqual(int(summary[1]), len(rows), title)
            for row in rows:
                cells = [cell.strip() for cell in row.strip("|").split("|")]
                self.assertEqual(len(cells), 4, row)
                action, status, _, evidence = cells
                self.assertTrue(all(cells), action)
                self.assertIn(status, statuses, action)
                observed[status] += 1
                if status in ("Tested", "Later PR") or status.startswith("In v"):
                    self.assertIn("](", evidence, action)
                for path in re.findall(r"\]\((crates/[^)#]+)", row):
                    self.assertTrue((ROOT / path).is_file(), f"{action} links to {path}")
            count += len(rows)
        self.assertEqual(count, total, "Check the comparison total")
        self.assertEqual(dict(observed), statuses, "Check the status totals")


if __name__ == "__main__":
    unittest.main()
