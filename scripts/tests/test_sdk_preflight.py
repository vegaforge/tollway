import subprocess
import tempfile
import unittest
from pathlib import Path

DISPATCHER = Path(__file__).resolve().parents[1] / "sdk-preflight.sh"


class SdkPreflightTest(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        for language in ("python", "go"):
            (self.root / "sdks" / language / "scripts").mkdir(parents=True)
        script = self.root / "sdks" / "python" / "scripts" / "preflight.sh"
        script.write_text(
            '#!/usr/bin/env bash\nprintf "%s\\n" "$@" > "$(dirname "$0")/args"\n',
            encoding="utf-8",
        )
        script.chmod(0o755)

    def tearDown(self) -> None:
        self.temp.cleanup()

    def dispatch(self, *args: str) -> str:
        completed = subprocess.run(
            ["bash", str(DISPATCHER), str(self.root), *args],
            capture_output=True,
            text=True,
            check=True,
        )
        return completed.stdout

    def test_dispatches_only_sdks_with_a_script(self) -> None:
        output = self.dispatch()
        self.assertIn("[python] SDK preflight", output)
        self.assertIn("without scripts/preflight.sh; skipping", output)
        self.assertEqual((self.root / "sdks/python/scripts/args").read_text(), "\n")

    def test_fast_is_forwarded(self) -> None:
        self.dispatch("--fast")
        self.assertEqual((self.root / "sdks/python/scripts/args").read_text(), "--fast\n")

    def test_language_filter_skips_other_sdks(self) -> None:
        output = self.dispatch("--language", "go")
        self.assertNotIn("[python] SDK preflight", output)
        self.assertIn("without scripts/preflight.sh; skipping", output)
        self.assertFalse((self.root / "sdks/python/scripts/args").exists())

    def test_unknown_language_is_an_error(self) -> None:
        completed = subprocess.run(
            ["bash", str(DISPATCHER), str(self.root), "--language", "haskell"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(completed.returncode, 2)
        self.assertIn("Unknown SDK language", completed.stderr)


if __name__ == "__main__":
    unittest.main()
