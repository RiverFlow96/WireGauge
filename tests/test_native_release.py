"""Offline tests for release assets and idempotent publication, with a fake gh CLI."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))
from verify_native_release import expected_files, verify_assets  # noqa: E402

VERSION = "0.8.0"
TAG = f"v{VERSION}"
NAMES = expected_files(VERSION)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def make_assets(directory, prefix):
    directory.mkdir()
    for name in NAMES[:-1]:
        (directory / name).write_bytes((prefix + name).encode())
    (directory / NAMES[-1]).write_text(
        "".join(f"{sha(directory / name)}  {name}\n" for name in NAMES[:-1]), encoding="ascii"
    )


def make_metadata(directory, draft=False):
    return {"tagName": TAG, "isDraft": draft, "isPrerelease": False,
            "assets": [{"name": name, "state": "uploaded", "size": (directory / name).stat().st_size,
                        "digest": "sha256:" + sha(directory / name)}
                       for name in NAMES]}


# The fixture rejects any unexpected command and logs publication attempts.
# It knows only synthetic local files and never executes GitHub/network requests.
FAKE_GH = r'''#!/usr/bin/env python3
import hashlib, json, os, pathlib, shutil, sys
args = sys.argv[1:]
root = pathlib.Path(os.environ["FAKE_ROOT"])
metadata = root / "release.json"
with (root / "calls").open("a") as log:
    print(args[1], file=log)
assert args[0] == "release" and args[2] == os.environ["TAG"]
if args[1] == "view":
    if not metadata.exists():
        raise SystemExit(1)
    print(metadata.read_text())
elif args[1] == "download":
    target = pathlib.Path(args[args.index("--dir") + 1])
    for i, arg in enumerate(args):
        if arg == "--pattern":
            name = args[i + 1]
            src = root / "published" / name
            if src.is_file():
                shutil.copyfile(src, target / name)
elif args[1] in ("create", "upload"):
    if args[1] == "create":
        assert "--draft" in args and "--verify-tag" in args and not metadata.exists()
    else:
        assert json.loads(metadata.read_text())["isDraft"]
    files = [pathlib.Path(arg) for arg in args if arg.startswith("dist/")]
    data = {"tagName": os.environ["TAG"], "isPrerelease": False, "isDraft": True,
            "assets": [{"name": p.name, "state": "uploaded", "size": p.stat().st_size,
                        "digest": "sha256:" + hashlib.sha256(p.read_bytes()).hexdigest()} for p in files]}
    metadata.write_text(json.dumps(data))
elif args[1] == "edit":
    assert "--draft=false" in args
    data = json.loads(metadata.read_text())
    assert data["isDraft"]
    data["isDraft"] = False
    metadata.write_text(json.dumps(data))
else:
    raise AssertionError("unexpected gh command")
'''


class AssetTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.path = Path(self.tmp.name) / "assets"
        make_assets(self.path, "fixture")
        self.metadata = make_metadata(self.path)

    def test_valid_release_with_or_without_api_digests(self):
        verify_assets(self.path, VERSION, self.metadata, "public")
        for asset in self.metadata["assets"]:
            del asset["digest"]
        verify_assets(self.path, VERSION, self.metadata, "public")

    def test_tampered_binary_fails_even_if_api_digest_unavailable(self):
        (self.path / NAMES[0]).write_bytes(b"tampered")
        self.metadata["assets"][0].pop("digest")
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            verify_assets(self.path, VERSION, self.metadata, "public")

    def test_manifest_rejects_missing_duplicate_and_unexpected_paths(self):
        manifest = self.path / NAMES[-1]
        valid = manifest.read_text()
        line = valid.splitlines()[0]
        for bad in (line + "\n", valid + line + "\n", valid.replace(NAMES[0], "../unsafe"), ""):
            with self.subTest(bad=bad):
                manifest.write_text(bad)
                with self.assertRaises(ValueError):
                    verify_assets(self.path, VERSION)

    def test_exact_asset_set_and_regular_files(self):
        extra = self.path / "extra.bin"
        extra.write_bytes(b"x")
        with self.assertRaisesRegex(ValueError, "exactly"):
            verify_assets(self.path, VERSION)
        extra.unlink()
        (self.path / NAMES[0]).unlink()
        (self.path / NAMES[0]).symlink_to(self.path / NAMES[1])
        with self.assertRaisesRegex(ValueError, "regular files"):
            verify_assets(self.path, VERSION)

    def test_wrong_metadata_tag_visibility_state_size_and_digest(self):
        for key, value in (("tagName", "v9.9.9"), ("isDraft", True), ("isPrerelease", True)):
            with self.subTest(key=key):
                with self.assertRaises(ValueError):
                    verify_assets(self.path, VERSION, {**self.metadata, key: value}, "public")
        for key, value in (("size", 1), ("digest", "sha256:" + "0" * 64), ("state", "new")):
            with self.subTest(key=key):
                wrong = make_metadata(self.path)
                wrong["assets"][0][key] = value
                with self.assertRaises(ValueError):
                    verify_assets(self.path, VERSION, wrong, "public")
        with self.assertRaises(ValueError):
            verify_assets(self.path, VERSION, {**self.metadata, "assets": self.metadata["assets"][:-1]}, "public")


@unittest.skipUnless(shutil.which("bash") and shutil.which("git"), "requires bash and git")
class PublishTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.fixture = self.root / "fixture"
        self.fixture.mkdir()
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self.bin = self.root / "bin"
        self.bin.mkdir()
        fake = self.bin / "gh"
        fake.write_text(FAKE_GH)
        fake.chmod(0o755)
        (self.repo / "packaging").mkdir()
        for name in ("verify_native_release.py", "publish_native_release.sh"):
            shutil.copyfile(ROOT / "packaging" / name, self.repo / "packaging" / name)
        make_assets(self.repo / "dist", "rebuilt")
        make_assets(self.fixture / "published", "original")
        self.env = {
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
            "FAKE_ROOT": str(self.fixture),
            "VERSION": VERSION,
            "TAG": TAG,
            "GITHUB_REF": f"refs/tags/{TAG}",
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
            "HOME": str(self.root),
        }
        for args in (["init", "-q"], ["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                                      "commit", "-q", "--allow-empty", "-m", "fixture"], ["tag", TAG]):
            subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True)

    def run_script(self):
        result = subprocess.run(["bash", "packaging/publish_native_release.sh"], cwd=self.repo, env=self.env,
                                capture_output=True, text=True, timeout=20)
        log = self.fixture / "calls"
        return result, log.read_text().splitlines() if log.exists() else []

    def set_existing(self, draft=False):
        path = self.fixture / "release.json"
        path.write_text(json.dumps(make_metadata(self.fixture / "published", draft)))
        return path

    def test_existing_valid_public_release_is_read_only_even_when_rebuild_differs(self):
        path = self.set_existing()
        before = path.read_bytes()
        self.assertNotEqual(sha(self.repo / "dist" / NAMES[0]), sha(self.fixture / "published" / NAMES[0]))
        result, calls = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(calls, ["view", "download"])
        self.assertEqual(path.read_bytes(), before)

    def test_public_missing_corrupt_or_extra_assets_never_replaced(self):
        path = self.set_existing()
        published = self.fixture / "published"
        (published / NAMES[0]).write_bytes(b"corrupt")
        result, calls = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(calls, ["view", "download"])
        (self.fixture / "calls").unlink()
        (published / NAMES[0]).unlink()
        result, calls = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(calls, ["view", "download"])
        (self.fixture / "calls").unlink()
        metadata = json.loads(path.read_text())
        metadata["assets"].append({"name": "extra.bin"})
        path.write_text(json.dumps(metadata))
        result, calls = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(calls, ["view", "download"])

    def test_new_release_is_draft_until_all_assets_are_verified(self):
        result, calls = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(calls, ["view", "create", "view", "edit"])
        self.assertFalse(json.loads((self.fixture / "release.json").read_text())["isDraft"])

    def test_ref_mismatch_and_corrupt_new_build_never_call_gh(self):
        self.env["GITHUB_REF"] = "refs/heads/main"
        result, calls = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(calls, [])
        self.env["GITHUB_REF"] = f"refs/tags/{TAG}"
        (self.repo / "dist" / NAMES[0]).write_bytes(b"bad rebuild")
        result, calls = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(calls, [])


if __name__ == "__main__":
    unittest.main()
