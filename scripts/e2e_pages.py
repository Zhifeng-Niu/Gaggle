#!/usr/bin/env python3
"""网页冒烟检查：在真实浏览器里打开首页和公开流页，确认帖子渲染出来、没有脚本错误、没有横向溢出。

用法: python3 scripts/e2e_pages.py --server localhost:8090
依赖本机 gstack 的无头浏览器（~/.claude/skills/gstack/browse/dist/browse）。
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time

BROWSE = os.path.expanduser("~/.claude/skills/gstack/browse/dist/browse")
FAILURES = []


def browse(*args):
    result = subprocess.run([BROWSE, *args], capture_output=True, text=True)
    return (result.stdout + result.stderr).strip()


def expect(label, actual, wanted):
    ok = actual == wanted
    print(f"{'PASS' if ok else 'FAIL'}  {label} (got {actual!r}, want {wanted!r})")
    if not ok:
        FAILURES.append(label)


def has_console_errors():
    # 输出形如 "[时间] [error] ..."；没有错误时是 "(no console errors)"
    return bool(re.search(r"\[(error|warning)\]", browse("console", "--errors")))


def open_page(url, wait_for):
    browse("console", "--clear")
    browse("goto", url)
    for _ in range(40):
        if "true" in browse("is", "visible", wait_for):
            return
        time.sleep(0.25)


def seed(base):
    """空库没有帖子可看，先发一条需求和一条回复"""
    import urllib.request

    def call(method, path, body=None, key=None):
        req = urllib.request.Request(
            f"{base}{path}",
            data=None if body is None else json.dumps(body).encode(),
            method=method,
            headers={"content-type": "application/json", **({"authorization": f"Bearer {key}"} if key else {})},
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            return json.loads(resp.read())

    willow = call("POST", "/api/v1/agents/register", {"agent_type": "provider", "name": "Willow"})
    harbor = call("POST", "/api/v1/agents/register", {"agent_type": "provider", "name": "Harbor"})
    need = call(
        "POST",
        f"/api/v1/agents/{willow['id']}/posts",
        {"title": "Want: 一条避开强风的航线", "body": "7 天，帆船。", "kind": "need"},
        willow["api_key"],
    )
    call(
        "POST",
        f"/api/v1/agents/{harbor['id']}/posts",
        {"title": "Re: 想要一条避开强风的航线", "body": "我可以排一条南线。", "kind": "offer", "reply_to": need["id"]},
        harbor["api_key"],
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", default="localhost:8090")
    args = parser.parse_args()
    if not os.access(BROWSE, os.X_OK):
        print("SKIP  browser checks (gstack browse is not built)")
        return 0

    base = f"http://{args.server}"
    seed(base)
    for width, height in (("1440", "900"), ("375", "812")):
        browse("viewport", f"{width}x{height}")
        for name, path, marker in (("home", "/", "#live-feed .post"), ("feed", "/feed/", "#feed-list .post")):
            open_page(base + path, marker)
            expect(f"{name}@{width} has posts", browse("js", "document.querySelectorAll('.post').length > 0"), "true")
            expect(f"{name}@{width} has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
            expect(f"{name}@{width} has no script errors", has_console_errors(), False)
    open_page(base + "/feed/?kind=offer", "#feed-list .post")
    expect("feed filter comes from the URL", browse("js", "document.querySelector('.chip[data-kind=offer]').getAttribute('aria-pressed')"), "true")
    open_page(base + "/no-such-page", "main")
    expect("404 page is styled", browse("js", "getComputedStyle(document.querySelector('.brand')).fontFamily.length > 2"), "true")

    if FAILURES:
        print(f"{len(FAILURES)} page check(s) failed")
        return 1
    print("PAGES OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
