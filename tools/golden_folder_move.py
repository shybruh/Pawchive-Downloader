"""Writes the reference answers of moving a creator's files to another folder (core/folder_mover.py,
bridge/app_bridge.py _folders_to_move) for the Rust port's test (src-tauri/src/watchlist/folder_move.rs).

    python tools/golden_folder_move.py

A made-up old folder and new folder: files only on one side, the same file on both (same size), a
different file with the same name (and its "(2)" taken already), folders on both sides (merged),
folders only on the old side (moved whole), an empty folder, names with odd characters. After the
move: the counts, every file moved (old → new), both folders' trees. Then which folders of a creator
may move (never the download folder, a folder holding the new one or inside it). Paths under the
temporary folder are written as <B>.
Output: desktop/src-tauri/tests/fixtures/folder_move.json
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
from core.folder_mover import count_files, move_folder_contents  # noqa: E402

FIXTURE = os.path.join(ROOT, "desktop", "src-tauri", "tests", "fixtures", "folder_move.json")

OLD = {
    "only_old.jpg": "a" * 10,
    "same.jpg": "s" * 20,
    "clash.png": "old version",
    "clash2.png": "old two",
    "Post A/1.jpg": "p" * 5,
    "Post A/2.jpg": "q" * 6,
    "Post A/deep/x.bin": "deep",
    "Shared/keep.txt": "shared old",
    "Shared/same_in.txt": "same inside",
    "Shared/Sub/n.txt": "n",
    "Folder clash/f.txt": "folder clash old",
    "日本 ✨/ü.gif": "unicode",
    "empty_dir/": None,
}
NEW = {
    "same.jpg": "s" * 20,
    "clash.png": "new version!!",
    "clash2.png": "new two!",
    "clash2 (2).png": "taken already",
    "Shared/same_in.txt": "same inside",
    "Shared/existing.txt": "only new",
    "Folder clash": "a file named like the old folder",
}


def build(base, tree):
    for rel, content in tree.items():
        p = os.path.join(base, rel.replace("/", os.sep))
        if content is None:
            os.makedirs(p, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8") as f:
            f.write(content)


def tree_of(base):
    if not os.path.isdir(base):
        return None
    out = {}
    for root, dirs, files in os.walk(base):
        rel_root = os.path.relpath(root, base).replace(os.sep, "/")
        if not files and not dirs and root != base:
            out[rel_root + "/"] = None
        for f in files:
            rel = (f if rel_root == "." else f"{rel_root}/{f}")
            with open(os.path.join(root, f), encoding="utf-8") as h:
                out[rel] = h.read()
    return dict(sorted(out.items()))


def main():
    base = tempfile.mkdtemp(prefix="pawchive_fmove_")
    try:
        B = os.path.realpath(base)
        old, new = os.path.join(B, "old"), os.path.join(B, "new")
        build(old, OLD)
        build(new, NEW)
        before = count_files(old)
        moved = []
        r = move_folder_contents(old, new, on_file=lambda a, b: moved.append([a, b]))
        move = {"count_before": list(before), "moved": r.moved, "duplicates": r.duplicates, "renamed": r.renamed,
                "errors": r.errors, "files": sorted(moved), "old_after": tree_of(old), "new_after": tree_of(new)}

        # Which of a creator's folders may move to the new one
        dl = os.path.join(B, "dl")
        for d in ["dl/A", "dl/A/inner", "other/A", "elsewhere/B", "newparent/target"]:
            os.makedirs(os.path.join(B, d.replace("/", os.sep)), exist_ok=True)
        me = SimpleNamespace(_download_dir=dl)
        pick = types.MethodType(AppBridge._folders_to_move, me)
        cases = []
        for dirs, target in [
            ([os.path.join(dl, "A"), os.path.join(B, "other", "A")], os.path.join(B, "newparent", "target")),
            ([dl, os.path.join(dl, "A")], os.path.join(B, "newparent", "target")),
            ([os.path.join(dl, "A")], os.path.join(dl, "A", "inner")),
            ([os.path.join(dl, "A", "inner")], os.path.join(dl, "A")),
            ([os.path.join(dl, "A"), os.path.join(dl, "a"), os.path.join(dl, "A") + "\\"], os.path.join(B, "elsewhere", "B")),
            ([os.path.join(B, "missing"), "", os.path.join(B, "other", "A")], os.path.join(B, "other", "A")),
            ([os.path.join(B, "other", "A").replace("\\", "/")], os.path.join(B, "OTHER", "a")),
        ]:
            entry = SimpleNamespace(download_dir=dirs[0], download_dirs=dirs[1:])
            cases.append({"dirs": dirs, "new_dir": target, "folders": pick(entry, target)})
        out = {"old_tree": OLD, "new_tree": NEW, "move": move, "download_dir": dl, "pick": cases}
        text = (json.dumps(out, ensure_ascii=False, indent=1).replace(json.dumps(B)[1:-1], "<B>")
                .replace(B.replace("\\", "/"), "<B>"))
    finally:
        shutil.rmtree(base, ignore_errors=True)
    with open(FIXTURE, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"wrote {FIXTURE}")


if __name__ == "__main__":
    main()
