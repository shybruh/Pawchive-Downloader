"""Writes the reference answers of the bridge's simple settings (bridge/app_bridge.py: pageStart …
telegramLiabilityAcknowledged, the setters that only store and save) for the Rust port's test
(src-tauri/src/bridge/window_settings.rs).

    python tools/golden_window_settings.py

For each setting: values set in turn (numbers, text, true/false, odd ones), what the setting holds
after each, whether it was announced and whether it saved the settings. Also Python's str(), bool()
and float() of the saved values the bridge reads at start (min_file_size is str(saved), the
true/false settings bool(saved), the delay float(saved)).
Output: desktop/src-tauri/tests/fixtures/window_settings.json
"""

import json
import os
import sys
from types import SimpleNamespace

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from bridge.app_bridge import AppBridge  # noqa: E402

FIXTURE = os.path.join(ROOT, "desktop", "src-tauri", "tests", "fixtures", "window_settings.json")

SETTINGS = {
    # prop: (attr, start value)
    "pageStart": ("_page_start", 1), "pageEnd": ("_page_end", 999999), "filterCharacters": ("_filter_characters", ""),
    "dateAfter": ("_date_after", ""), "dateBefore": ("_date_before", ""), "minFileSize": ("_min_file_size", ""),
    "maxFileSize": ("_max_file_size", ""), "filterType": ("_filter_type", "all"), "skipArchives": ("_skip_archives", False),
    "downloadThumbnailsOnly": ("_download_thumbnails_only", False), "fallbackToThumbnails": ("_fallback_to_thumbnails", False),
    "redownloadSmallFiles": ("_redownload_small_files", False), "skipPostCovers": ("_skip_post_covers", False),
    "datePrefix": ("_date_prefix", True), "fileIndexPrefix": ("_file_index_prefix", False),
    "autoDeleteFailed": ("_auto_delete_failed", False), "filenameStyle": ("_filename_style", "post_title"),
    "filenameTemplate": ("_filename_template", "{title} - {orig_name}"), "downloadDelay": ("_download_delay", 2.0),
    "savePostMetadata": ("_save_post_metadata", True), "downloadEmbeds": ("_download_embeds", True),
    "openFolderOnComplete": ("_open_folder_on_complete", False), "playCompletionSound": ("_play_completion_sound", False),
    "telegramSafetyAcknowledged": ("_telegram_safety_acknowledged", False),
    "telegramLiabilityAcknowledged": ("_telegram_liability_acknowledged", False),
}
VALUES = {
    "int": [5, 5, 0, -3, 1, 250, 999999],
    "str": ["x", "x", "", "日本語 ✨", "100", "all"],
    "bool": [True, True, False, 1, 0, False],
    "float": [2.5, 2.5, 0.125, 2.675, 3, 0, 1.005, 10.0],
}
KIND = {"pageStart": "int", "pageEnd": "int", "downloadDelay": "float"}
SAVED = [None, "", "12", 12, 12.5, True, False, 0, 1, "false", "0", [], {}, [1], "日本"]


def main():
    out = {"settings": {}, "conversions": []}
    for prop, (attr, start) in SETTINGS.items():
        kind = KIND.get(prop) or ("bool" if isinstance(start, bool) else "str")
        calls = {"emit": 0, "save": 0}
        me = SimpleNamespace(**{attr: start})
        sig = SimpleNamespace(emit=lambda: calls.__setitem__("emit", calls["emit"] + 1))
        setattr(me, prop + "Changed", sig)
        me.saveSettings = lambda: calls.__setitem__("save", calls["save"] + 1)
        fset = getattr(AppBridge, prop).fset
        steps = []
        for v in VALUES[kind]:
            calls["emit"] = calls["save"] = 0
            fset(me, v)
            steps.append({"set": v, "holds": getattr(me, attr), "announced": calls["emit"] > 0, "saved": calls["save"] > 0})
        out["settings"][prop] = {"kind": kind, "start": start, "steps": steps}
    for v in SAVED:
        row = {"value": v, "str": str(v), "bool": bool(v)}
        try:
            row["float"] = float(v)
        except (TypeError, ValueError):
            row["float"] = None
        out["conversions"].append(row)
    with open(FIXTURE, "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, ensure_ascii=False, indent=1)
    print(f"wrote {FIXTURE}: {len(out['settings'])} settings")


if __name__ == "__main__":
    main()
