#!/usr/bin/env python3
"""接口文档与代码是否一致：双向核对。

- 代码里（src/api/routes.rs）的每个"方法 + 路径"都必须出现在文档 frontend/docs/index.html 里
- WebSocket 的每个事件名（src/api/ws.rs 的 WsIncoming / WsOutgoing）都必须出现在文档里
- 文档里写的每个接口路径都必须真的存在于代码里

用法: python3 scripts/e2e_docs.py
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
ROUTES = (ROOT / "src" / "api" / "routes.rs").read_text()
WS = (ROOT / "src" / "api" / "ws.rs").read_text()
DOCS = (ROOT / "frontend" / "docs" / "index.html").read_text()
FAILURES = []


def expect(label, actual, wanted):
    ok = actual == wanted
    print(f"{'PASS' if ok else 'FAIL'}  {label} (got {actual!r}, want {wanted!r})")
    if not ok:
        FAILURES.append(label)


def route_calls(text):
    """逐个取出 .route( … ) 括号里的内容，括号可以嵌套"""
    position = 0
    while True:
        start = text.find(".route(", position)
        if start < 0:
            return
        depth, index = 0, start + len(".route")
        while index < len(text):
            if text[index] == "(":
                depth += 1
            elif text[index] == ")":
                depth -= 1
                if depth == 0:
                    break
            index += 1
        yield text[start + len(".route(") : index]
        position = index


def snake_case(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def main():
    # 代码 → 文档
    code_endpoints = set()
    for call in route_calls(ROUTES):
        path = re.match(r'\s*"([^"]+)"', call).group(1)
        for method, marker in (("GET", "get("), ("POST", "post("), ("PUT", "put("), ("DELETE", ".delete(")):
            if marker in call:
                code_endpoints.add(f"{method} {path}")
    missing = sorted(endpoint for endpoint in code_endpoints if endpoint not in DOCS)
    expect("every method + path in the code is documented", missing, [])

    events = []
    for enum in ("WsIncoming", "WsOutgoing"):
        body = re.search(rf"pub enum {enum} \{{(.*?)\n\}}", WS, re.S).group(1)
        events += [snake_case(name) for name in re.findall(r"^    ([A-Z][A-Za-z]+)", body, re.M)]
    missing_events = sorted(event for event in events if f"<code>{event}</code>" not in DOCS)
    expect("every WebSocket event is documented", missing_events, [])

    # 文档 → 代码：文档表格里的接口都写成 <code>方法 路径</code>，只核对这些条目
    documented_endpoints = {f"{method} {path}" for method, path in re.findall(r"<code>(GET|POST|PUT|DELETE) (/[^<]+)</code>", DOCS)}
    unknown = sorted(endpoint for endpoint in documented_endpoints if endpoint not in code_endpoints)
    expect("every documented endpoint really exists in the code", unknown, [])

    if FAILURES:
        print(f"{len(FAILURES)} docs check(s) failed")
        return 1
    print(f"DOCS OK ({len(code_endpoints)} endpoints, {len(events)} WebSocket events)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
