"""Writes the reference answers of the queue file (bridge/app_bridge.py _read_queue_file,
_safe_import_path, _verify_task_on_disk, _queue_snapshot) for the Rust port's test
(src-tauri/src/downloader/queue_file.rs).

    python tools/golden_queue_file.py

A made-up download folder and Watchlist folder with files already there (whole, part-way, empty);
queue files from another computer with paths inside the download folders, under the exporting
computer's download folder, anywhere else (the Startup folder…), relative, on Linux; links that
aren't http(s) / tg; files that aren't queue files. The export's snapshot of a few files.
Paths under the temporary folder are written as <B>.
Output: desktop/src-tauri/tests/fixtures/queue_file.json
"""

import json
import os
import shutil
import sys
import tempfile
import types
from types import SimpleNamespace

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from bridge.app_bridge import AppBridge  # noqa: E402
from bridge.queue_model import format_size  # noqa: E402
from core import logger as logmod  # noqa: E402

FIXTURE = os.path.join(ROOT, "desktop", "src-tauri", "tests", "fixtures", "queue_file.json")

FIELDS = ("url", "target_path", "status", "downloaded_bytes", "file_size", "creator_name")


def fake_bridge(B):
    me = SimpleNamespace(_download_dir=os.path.join(B, "dl"),
                         _watchlist_manager=SimpleNamespace(entries=[SimpleNamespace(download_dir=os.path.join(B, "wl1"), download_dirs=[os.path.join(B, "wl2")])]),
                         _queue_model=SimpleNamespace(_format_size=format_size),
                         _threads_count=4, _user_agent="UA", _subfolder_per_post=True, _date_prefix=False, _file_index_prefix=True)
    for name in ("_allowed_download_roots", "_inside_allowed_root", "_safe_import_path", "_read_queue_file", "_queue_snapshot"):
        setattr(me, name, types.MethodType(getattr(AppBridge, name), me))
    me._verify_task_on_disk = AppBridge._verify_task_on_disk
    return me


def main():
    base = tempfile.mkdtemp(prefix="pawchive_qfile_")
    warnings = []
    real_warning = logmod.logger.warning
    logmod.logger.warning = lambda msg, *a, **k: warnings.append(str(msg))
    try:
        B = os.path.realpath(base)
        for d in ["dl\\Alice [patreon]\\post", "wl1\\Bob", "wl2"]:
            os.makedirs(os.path.join(B, d), exist_ok=True)
        files = {"dl\\Alice [patreon]\\post\\whole.jpg": 1000, "dl\\Alice [patreon]\\post\\part.jpg": 400,
                 "dl\\Alice [patreon]\\post\\empty.jpg": 0, "wl1\\Bob\\any.png": 50}
        for f, n in files.items():
            with open(os.path.join(B, f), "wb") as h:
                h.write(b"x" * n)
        me = fake_bridge(B)
        dl = os.path.join(B, "dl")

        def t(url, path, **kw):
            return dict({"url": url, "target_path": path, "post_title": "P", "creator_name": "Alice", "service": "patreon",
                         "post_id": "1", "file_id": path[-12:]}, **kw)
        tasks = [
            t("https://x/1", os.path.join(dl, "Alice [patreon]", "post", "whole.jpg"), file_size=1000, status="pending"),
            t("https://x/2", os.path.join(dl, "Alice [patreon]", "post", "part.jpg"), file_size=1000, status="downloading"),
            t("https://x/3", os.path.join(dl, "Alice [patreon]", "post", "whole.jpg"), file_size=0, status="failed"),
            t("https://x/4", os.path.join(dl, "Alice [patreon]", "post", "empty.jpg"), file_size=10, status="retrying"),
            t("https://x/5", os.path.join(dl, "Alice [patreon]", "post", "new.jpg"), status="retrying"),
            t("HTTP://x/6", os.path.join(B, "wl1", "Bob", "any.png"), file_size=40),
            t("https://x/7", os.path.join(B, "wl2", "deep", "x.bin"), status="completed", downloaded_bytes=5),
            t("https://x/8", "E:\\old\\dl\\Carol [fanbox]\\p 1\\c.jpg"),
            t("https://x/9", "C:\\Users\\me\\AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Startup\\evil.exe"),
            t("https://x/10", "relative\\folder\\r.jpg"),
            t("https://x/11", "..\\..\\escape\\e.jpg"),
            t("https://x/12", "C:"),
            t("https://x/13", "/mnt/e/old/dl/Dave/d.jpg"),
            t("https://x/14", "E:\\old\\dl"),
            t("https://x/15", "Z:\\bad<name>|here?\\f*le:.jpg"),
            t("tg://msg/16", "E:\\old\\dl\\Tele\\t.mp4"),
            t("ftp://x/17", os.path.join(dl, "f.jpg")),
            t("", os.path.join(dl, "g.jpg")),
            t("https://x/19", ""),
            "not a task", 5, None,
        ]
        files_in = [
            ("settings root", {"settings": {"download_dir": "E:\\old\\dl"}, "tasks": tasks}),
            ("summary root", {"_summary": {"destination_directory": "/mnt/e/old/dl"}, "tasks": tasks}),
            ("no root", {"tasks": tasks}),
            ("no tasks", {"settings": {}}),
            ("empty tasks", {"tasks": []}),
            ("tasks not a list", {"tasks": {"a": 1}}),
            ("a list", [1, 2]),
            ("not json", "{oops"),
        ]
        reads = []
        for name, content in files_in:
            path = os.path.join(B, name.replace(" ", "_") + ".json")
            with open(path, "w", encoding="utf-8") as h:
                h.write(content if isinstance(content, str) else json.dumps(content, ensure_ascii=False))
            warnings.clear()
            me._allowed_roots_cache = None
            try:
                got = me._read_queue_file(path)
                reads.append({"name": name, "content": content, "ok": True, "warnings": list(warnings),
                              "tasks": [dict({k: getattr(x, k) for k in FIELDS}, progress_pct=x.progress_pct) for x in got]})
            except Exception as e:
                reads.append({"name": name, "content": content, "ok": False, "error": type(e).__name__})
        snaps = []
        for tasks_s, groups in [
            ([{"status": "completed", "file_size": 1000, "downloaded_bytes": 1000, "creator_name": "Bob"},
              {"status": "failed", "file_size": 3000, "downloaded_bytes": 100, "creator_name": "Alice"},
              {"status": "downloading", "file_size": 0, "downloaded_bytes": 2048, "creator_name": ""},
              {"status": "pending", "file_size": 5 * 1024 ** 3, "downloaded_bytes": 0, "creator_name": "Alice"},
              {"status": "cancelled", "file_size": None, "downloaded_bytes": None, "creator_name": None}], [{"batchId": "a"}, {"batchId": "b"}]),
            ([{"status": "completed", "file_size": 0, "downloaded_bytes": 0, "creator_name": "Zoë"}], []),
            ([], []),
        ]:
            snaps.append({"tasks": tasks_s, "groups": groups,
                          "snapshot": me._queue_snapshot(tasks_s, groups, "2.0.4", "2026-11-15 10:00:00")})
        out = {"files": files, "download_dir": dl, "reads": reads, "snapshots": snaps}
        text = json.dumps(out, ensure_ascii=False, indent=1).replace(json.dumps(B)[1:-1], "<B>")
    finally:
        logmod.logger.warning = real_warning
        shutil.rmtree(base, ignore_errors=True)
    with open(FIXTURE, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {FIXTURE}: {len(reads)} files read, {len(snaps)} snapshots")


if __name__ == "__main__":
    main()
