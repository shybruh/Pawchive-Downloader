"""Writes the reference answers of the failed files' report (bridge/app_bridge.py _failed_report_text),
the batch link loader (services/batch_loader.py) and the queued-link identity (bridge/app_bridge.py
_get_link_identity) for the Rust port's test (src-tauri/src/downloader/batch.rs).

    python tools/golden_batch.py

Output: desktop/src-tauri/tests/fixtures/batch.json
"""

import json
import os
import sys
import types
from types import SimpleNamespace

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, ROOT)

from bridge.app_bridge import AppBridge  # noqa: E402
from bridge.queue_model import format_size  # noqa: E402
from core.downloader import DownloadTask  # noqa: E402
from core.parser import LinkParser  # noqa: E402
from services.batch_loader import BatchLoader  # noqa: E402

FIXTURE = os.path.join(ROOT, "desktop", "src-tauri", "tests", "fixtures", "batch.json")

TEXTS = [
    "",
    "https://cum.st/patreon/user/1\nhttps://cum.st/patreon/user/1\n  # a comment https://x/skip\n// another https://x/skip2\n",
    "see https://kemono.cr/fanbox/user/9/post/7. and (https://x.test/a?b=1&c=2), \"https://q.test/z\" <https://angle.test/p>",
    "nhentai.net/g/12345\n//saint2.su/embed/abc\n  saint2.su/v/x  \nplain words\nhttp://insecure.test/x!?\n",
    "a\r\nhttps://crlf.test/1\rhttps://cr.test/2\x0bhttps://vt.test/3\x0chttps://ff.test/4\x1chttps://fs.test/5\x85https://nel.test/6\u2028https://ls.test/7\u2029https://ps.test/8",
    "\ufeffhttps://bom.test/1\n\u3000https://wide-space.test/2\u3000\nHTTPS://UPPER.test/3\nhttps://x.test/日本語/パス\n",
    "https://end.test/a.,;!?'\")>]}\nhttps://mid.test/a)b\n",
]
LINKS = [
    "https://cum.st/patreon/user/123", "https://cum.st/patreon/user/123/post/456", "https://kemono.cr/Fanbox/user/AbC",
    "https://pawchive.pw/onlyfans/user/405309258/post/2692395466", "https://bunkr.cr/a/XyZ1", "https://www.erome.com/a/AbCd",
    "https://nhentai.net/g/12345/", "https://t.me/somechannel/77", "https://cum.st/fansly/user/9/dms", "not a link",
]


def main():
    tasks = []
    for i, (fname, size, err, retries, fb, post_url, service, post_id, creator) in enumerate([
        ("a.jpg", 1500, "HTTP 404", 2, ["https://m1/a", "https://m2/a", "https://m3/a", "https://m4/a"], "", "patreon", "11", "Alice"),
        ("b.mp4", 0, "", 0, [], "https://custom/post/22", "fanbox", "22", ""),
        ("c.zip", 5 * 1024 ** 3, "Timeout", 5, [], "", "", "", "Bob"),
        ("d.png", 2048, "HTTP 500", 1, [], "", "patreon", "11", "Alice"),
        ("日本.gif", 10, None, 0, ["https://only/1"], "", "onlyfans", "x", "Zoë"),
    ]):
        t = DownloadTask(url=f"https://dl.test/{i}/{fname}" if i != 2 else "", target_path=f"D:\\dl\\{creator or 'x'}\\{fname}",
                         post_title=["Title A", "", "T", "Title A", "日本語"][i], creator_name=creator, service=service,
                         post_id=post_id, file_id=f"f{i}", file_size=size, post_url=post_url)
        t.error_msg = err
        t.retry_count = retries
        t.fallback_urls = fb
        tasks.append(t)
    me = SimpleNamespace(_queue_model=SimpleNamespace(_format_size=format_size))
    report = types.MethodType(AppBridge._failed_report_text, me)
    reports = [{"tasks": [t.to_dict() for t in ts], "text": report(ts, "2026-11-19 12:00:00")}
               for ts in (tasks, tasks[:1], [])]
    texts = [{"text": t, "urls": BatchLoader.parse_urls_from_text(t)} for t in TEXTS]
    ident = types.MethodType(AppBridge._get_link_identity, SimpleNamespace())
    links = []
    for u in LINKS:
        p = LinkParser.parse(u)
        links.append({"url": u, "valid": bool(p.is_valid), "identity": list(ident(p)) if p.is_valid else None})
    out = {"reports": reports, "texts": texts, "links": links}
    with open(FIXTURE, "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, ensure_ascii=False, indent=1)
    print(f"wrote {FIXTURE}: {len(reports)} reports, {len(texts)} texts, {len(links)} links")


if __name__ == "__main__":
    main()
