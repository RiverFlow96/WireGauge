import fcntl
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

SPEC=importlib.util.spec_from_file_location("stop_old",Path(__file__).resolve().parents[1]/"packaging"/"stop_old.py")
stop_old=importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(stop_old)

class StopOldTests(unittest.TestCase):
    def test_cross_name_daemon_releases_legacy_lock(self):
        # Real same-user subprocess of a tiny isolated fixture, never a user daemon.
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            legacy=root/"flownet";legacy.mkdir()
            history=legacy/"traffic.sqlite3";history.write_bytes(b"test history preserved")
            fixture=root/"fixture";fixture.mkdir()
            (fixture/"vigia.py").write_text(
                "import fcntl,json,os,signal,time\n"
                "from pathlib import Path\n"
                "p=Path(os.environ['TEST_LEGACY'])\n"
                "with (p/'service.lock').open('a') as lock:\n"
                " fcntl.flock(lock,fcntl.LOCK_EX)\n"
                " (p/'session.json').write_text(json.dumps({'pid':os.getpid()}))\n"
                " signal.pause()\n"
            )
            child=subprocess.Popen([sys.executable,"-m","vigia","serve"],cwd=fixture,
                env={**os.environ,"TEST_LEGACY":str(legacy)})
            try:
                deadline=time.monotonic()+3
                while not (legacy/"session.json").exists() and time.monotonic()<deadline:time.sleep(.02)
                self.assertTrue((legacy/"session.json").exists())
                stop_old.stop_old(root,timeout=1)
                self.assertEqual(child.wait(timeout=2),-15)
                self.assertEqual(history.read_bytes(),b"test history preserved")
                self.assertTrue((legacy/"service.lock").exists())
                self.assertTrue((legacy/"session.json").exists())
            finally:
                if child.poll() is None:child.terminate();child.wait(timeout=2)

    def test_unknown_pid_is_not_signaled_and_busy_lock_not_deleted(self):
        with tempfile.TemporaryDirectory() as directory:
            base=Path(directory);legacy=base/"vigia";legacy.mkdir()
            child=subprocess.Popen([sys.executable,"-c","import time;time.sleep(15)"])
            try:
                (legacy/"session.json").write_text(json.dumps({"pid":child.pid}))
                with (legacy/"service.lock").open("a") as lock:
                    fcntl.flock(lock,fcntl.LOCK_EX)
                    with self.assertRaisesRegex(SystemExit,"No se liberó"):
                        stop_old.stop_old(base,timeout=.1)
                self.assertIsNone(child.poll())
                self.assertTrue((legacy/"service.lock").is_file())
            finally:child.terminate();child.wait(timeout=2)

    def test_no_old_data_not_created(self):
        with tempfile.TemporaryDirectory() as directory:
            base=Path(directory)
            stop_old.stop_old(base,timeout=.1)
            self.assertEqual(list(base.iterdir()),[])
