import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class RustReleaseTests(unittest.TestCase):
    @unittest.skipUnless(os.name == "nt", "Requires Windows PowerShell")
    def test_postinstall_initialization(self):
        source = (ROOT / "packaging/install/nsis-postinstall.ps1").read_text(encoding="utf-8-sig")
        # Exercise parameter binding without executing privileged installation steps.
        init, marker, _ = source.partition("function Write-Log")
        self.assertTrue(marker)
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "init.ps1"
            script.write_text(init + 'if ($script:AppHome -ne (Join-Path $env:APPDATA "Alembic-Rust")) { exit 2 }', encoding="utf-8-sig")
            subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                            "-File", str(script), "-InstallDir", tmp, "-AppExe", "ALEMBIC.exe",
                            "-Version", "0.1.0"], check=True)

    def test_retry_after_postinstall_failure(self):
        installer = (ROOT / "packaging/nsis/installer.nsh").read_text(encoding="utf-8-sig")
        self.assertIn(r'IfFileExists "$INSTDIR\install.json" alembic_check_payload', installer)
        for file in ("app.asar", r"install\nsis-postinstall.ps1", r"backend\rust-notices.txt"):
            self.assertIn(f'IfFileExists "$INSTDIR\\resources\\{file}" 0 alembic_target_invalid', installer)

    def test_uninstall_scope(self):
        worker = (ROOT / "packaging/install/uninstall-worker.ps1").read_text(encoding="utf-8-sig")
        self.assertIn('Join-Path $env:APPDATA "Alembic-Rust"', worker)
        self.assertIn("ReparsePoint", worker)
        installer = (ROOT / "packaging/nsis/installer.nsh").read_text(encoding="utf-8-sig")
        self.assertNotIn('RMDir /r "$INSTDIR"', installer)
        self.assertNotIn('taskkill /IM', installer)

    def test_backend_layout(self):
        config = json.loads((ROOT / "desktop/package.json").read_text(encoding="utf8"))["build"]
        self.assertIn("sidecar.js", config["files"])
        sources = {entry["to"]: entry["from"] for entry in config["extraResources"]}
        self.assertEqual(sources["backend"], "../dist/alembic-rust")
        self.assertEqual(sources["backend/runtimes/win32-x64"], "../runtimes/win32-x64")
        for name in ("build-release.ps1", "install/nsis-postinstall.ps1"):
            script = (ROOT / "packaging" / name).read_text(encoding="utf-8-sig")
            for file in ("alembic-backend.exe", "rust-notices.txt", "installed.json"):
                self.assertIn(file, script)

    def test_no_legacy_fallback(self):
        main = (ROOT / "desktop/main.js").read_text(encoding="utf8")
        self.assertNotIn("resolvePython", main)
        self.assertNotIn("ALEMBIC_PORT_FILE", main)
        self.assertNotIn(' : url}', main)
        build = (ROOT / "packaging/build.ps1").read_text(encoding="utf-8-sig")
        self.assertIn("--locked", build)
        self.assertNotIn("PyInstaller", build)
        self.assertIn("Alembic-Rust", (ROOT / "packaging/install/nsis-postinstall.ps1").read_text(encoding="utf-8-sig"))
