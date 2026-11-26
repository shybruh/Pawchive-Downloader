"""Writes the reference answers of a cloud link's download folder (bridge/app_bridge.py
_cloud_target_dir and _make_cloud_task) for the Rust port's test (src-tauri/src/downloader/cloud_task.rs).

    python tools/golden_cloud_target.py

A made-up download folder with creator folders under either name; links with and without their
post's title and creator, posts the character or skip-word filters leave out, "Subfolder per post"
and "Site in folder name" on and off. Paths under the temporary folder are written as <B>.
Output: desktop/src-tauri/tests/fixtures/cloud_target.json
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
from core import folder_naming  # noqa: E402
from core.filter_engine import FilterOptions  # noqa: E402

FIXTURE = os.path.join(ROOT, "desktop", "src-tauri", "tests", "fixtures", "cloud_target.json")

ITEMS = [
    ("https://mega.nz/folder/abc#key", {"title": "Pack 1", "creator": "Alice", "service": "patreon", "post_id": "11", "tags": ["blue"], "content": "hi"}),
    ("https://mega.nz/file/x#y", {"title": "Untitled", "creator": "Alice", "service": "patreon", "post_id": "12"}),
    ("https://drive.google.com/file/d/ID/view", {"title": "Cloud File", "creator": "", "service": ""}),
    ("https://www.dropbox.com/s/z/f.zip", {"title": "Bad: Name/Here*?", "creator": "Bob", "service": "", "post_id": "3"}),
    ("https://gofile.io/d/abc", {"title": "Set", "creator": "carol", "service": "fanbox", "post_id": "4", "tags": ["Red"], "content": "the end"}),
    ("https://gofile.io/d/def", {"title": "Spoiler post", "creator": "Dave", "service": "fantia", "post_id": "5"}),
    ("https://mega.nz/folder/q#w", {}),
    ("https://example.com/other", {"title": "Other host", "creator": "Eve", "service": "x"}),
]
OPTIONS = [
    ("plain", {}),
    ("characters", {"characters": "Red", "character_scope": "both"}),
    ("skip words", {"skip_words": "spoiler", "skip_scope": "posts"}),
    ("skip words in files only", {"skip_words": "spoiler", "skip_scope": "files"}),
    ("no post folders", {"subfolder_per_post": False}),
]


def main():
    base = tempfile.mkdtemp(prefix="pawchive_cloudt_")
    try:
        B = os.path.realpath(base)
        dl = os.path.join(B, "dl")
        for d in ["Alice [patreon]", "carol", "Dave [fantia]"]:
            os.makedirs(os.path.join(dl, d), exist_ok=True)
        cases = []
        for include in (True, False):
            folder_naming.include_service = include
            for oname, od in OPTIONS:
                opts = FilterOptions.from_dict(od)
                me = SimpleNamespace(_download_dir=dl, _subfolder_per_post=opts.subfolder_per_post)
                target_dir = types.MethodType(AppBridge._cloud_target_dir, me)
                for url, item in ITEMS:
                    t = AppBridge._make_cloud_task(url, item, {}, dl)
                    got = target_dir(t, opts)
                    cases.append({"include_service": include, "options_name": oname, "options": opts.to_dict(), "url": url,
                                  "item": item, "task": {"target_path": t.target_path, "post_title": t.post_title,
                                                         "creator_name": t.creator_name, "service": t.service, "post_id": t.post_id,
                                                         "file_id": t.file_id, "batch_id": t.batch_id},
                                  "cloud_item": t.cloud_item, "folder": got})
        folder_naming.include_service = True
        text = json.dumps({"download_dir": dl, "cases": cases}, ensure_ascii=False, indent=1).replace(json.dumps(B)[1:-1], "<B>")
    finally:
        shutil.rmtree(base, ignore_errors=True)
    with open(FIXTURE, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {FIXTURE}: {len(cases)} cases")


if __name__ == "__main__":
    main()
