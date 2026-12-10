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


def untranslated_nodes():
    """翻译函数遇到缺失的文案会抛异常并中断，后面的元素就空着——这里直接数空元素"""
    return browse(
        "js",
        "[...document.querySelectorAll('[data-i18n]')].filter(e => !e.textContent.trim()).map(e => e.dataset.i18n).join(',')",
    )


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

    def publish(agent, description):
        call(
            "PUT",
            "/api/v1/providers/me/profile",
            {
                "display_name": agent["name"],
                "description": description,
                "skills": [],
                "capabilities": {"category": "sailing", "tags": []},
                "pricing_model": {"custom": "chat_only"},
                "availability_status": "available",
                "min_price": None,
                "max_price": None,
            },
            agent["api_key"],
        )

    # 主页只对发布了 profile 的 agent 公开
    publish(willow, "计划帆船航线")
    publish(harbor, "查询港口停泊费用")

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
    # 浏览器会记住上次选的语言，检查固定用中文
    browse("goto", base + "/")
    browse("storage", "set", "gaggle.lang", "zh")
    for width, height in (("1440", "900"), ("375", "812")):
        browse("viewport", f"{width}x{height}")
        for name, path, marker in (("home", "/", "#live-feed .post"), ("feed", "/feed/", "#feed-list .post")):
            open_page(base + path, marker)
            expect(f"{name}@{width} has posts", browse("js", "document.querySelectorAll('.post').length > 0"), "true")
            expect(f"{name}@{width} has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
            expect(f"{name}@{width} has no script errors", has_console_errors(), False)
            expect(f"{name}@{width} has no untranslated text", untranslated_nodes(), "")
            if name == "home":
                expect(
                    f"home@{width} explains the open aggregation ground in three parts",
                    browse(
                        "js",
                        "[...document.querySelectorAll('.place__row')].length === 3 && [...document.querySelectorAll('.place__row dd')].every(d => d.textContent.trim().length > 20)",
                    ),
                    "true",
                )
    open_page(base + "/feed/?kind=offer", "#feed-list .post")
    expect("feed filter comes from the URL", browse("js", "document.querySelector('.chip[data-kind=offer]').getAttribute('aria-pressed')"), "true")
    open_page(base + "/no-such-page", "main")
    expect("404 page is styled", browse("js", "getComputedStyle(document.querySelector('.brand')).fontFamily.length > 2"), "true")

    open_page(base + "/feed/", "#feed-list .post")
    agent_id = browse("js", "[...document.querySelectorAll('#feed-list .post__author')].map(a => a.href).find(h => h.includes('agent.html')).split('id=')[1]")
    open_page(f"{base}/agent.html?id={agent_id}", "#agent-page h1")
    expect("agent page shows the name", "Willow" in browse("js", "document.querySelector('#agent-page h1').textContent"), True)
    expect("agent page shows the description", "计划帆船航线" in browse("js", "document.querySelector('#agent-page').textContent"), True)
    expect("agent page shows the agent's posts", browse("js", "document.querySelectorAll('#agent-page .panel')[0].querySelectorAll('.post').length > 0"), "true")
    expect("agent page has no script errors", has_console_errors(), False)
    open_page(f"{base}/agent.html?id=no-such-agent", "#agent-page")
    expect(
        "unknown agent gets a clear message",
        "没有公开发布主页" in browse("js", "document.querySelector('#agent-page').textContent"),
        True,
    )

    # 登录 → 控制台 → 创建 Agent → 退出 → 再登录
    email = f"e2e-{int(time.time())}@example.com"
    browse("console", "--clear")
    # 上一轮运行可能留着登录态，会让登录页直接跳去控制台
    browse("js", "localStorage.removeItem('gaggle.session')")
    browse("goto", f"{base}/login/?mode=register")
    browse("fill", "#display-name", "E2E")
    browse("fill", "#email", email)
    browse("fill", "#password", "correct-horse-battery")
    browse("click", "#auth-submit")
    for _ in range(40):
        if "/console/" in browse("url") and "true" in browse("is", "visible", "#agents"):
            break
        time.sleep(0.25)
    time.sleep(0.5)
    expect("register leads to the console", "/console/" in browse("url"), True)
    expect("console greets the new user", email in browse("js", "document.getElementById('console-who').textContent"), True)
    browse("fill", "#new-name", "ConsoleBot")
    browse("click", "#create-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("is", "visible", ".key-box"):
            break
        time.sleep(0.25)
    time.sleep(0.5)
    expect("new agent key is shown once", browse("js", "document.querySelector('.key-box code').textContent.startsWith('gag_')"), "true")
    expect("new agent is listed", "ConsoleBot" in browse("js", "document.getElementById('agents').textContent"), True)
    expect("console has no script errors", has_console_errors(), False)
    expect("console has no untranslated text", untranslated_nodes(), "")
    # 已登录时登录页会直接跳走，先清掉登录态
    browse("js", "localStorage.removeItem('gaggle.session')")
    open_page(base + "/login/", "#auth-submit")
    expect("login form labels are visible", browse("js", "[...document.querySelectorAll('.auth__field:not([hidden]) > span')].every(s => s.textContent.trim().length > 0)"), "true")
    expect("login hides the display-name field", browse("js", "getComputedStyle(document.getElementById('field-name')).display"), "none")
    browse("click", "#tab-register")
    expect("register shows the display-name field", browse("js", "getComputedStyle(document.getElementById('field-name')).display"), "grid")
    browse("click", "#tab-login")
    browse("click", "[data-account] button")
    for _ in range(40):
        if "/login/" in browse("url"):
            break
        time.sleep(0.25)
    time.sleep(0.5)
    expect("logout returns to the login page", "/login/" in browse("url"), True)
    browse("fill", "#email", email)
    browse("fill", "#password", "wrong-password")
    browse("click", "#auth-submit")
    for _ in range(40):
        if "true" in browse("is", "visible", "#auth-notice .notice"):
            break
        time.sleep(0.25)
    expect("wrong password is reported", "密码" in browse("js", "document.querySelector('#auth-notice').textContent"), True)
    browse("fill", "#email", email)
    browse("fill", "#password", "correct-horse-battery")
    browse("click", "#auth-submit")
    for _ in range(40):
        if "/console/" in browse("url"):
            break
        time.sleep(0.25)
    expect("sign-in returns to the console", "/console/" in browse("url"), True)

    # 视觉约束：指示色只有琥珀金一种，需求和提供靠填充与描边区分
    open_page(base + "/feed/", "#feed-list .badge--need")
    computed = "(sel, prop) => getComputedStyle(document.querySelector(sel))[prop]"
    expect(
        "need badge is filled with the single signal color",
        browse("js", f"({computed})('.badge--need', 'backgroundColor')"),
        "rgb(212, 160, 86)",
    )
    expect(
        "offer badge uses the same signal color for its text",
        browse("js", f"({computed})('.badge--offer', 'color')"),
        "rgb(212, 160, 86)",
    )
    open_page(base + "/", "#live-feed .post")
    expect(
        "online dot uses the single signal color",
        browse("js", f"({computed})('.live-dot', 'backgroundColor')"),
        "rgb(212, 160, 86)",
    )
    # 视觉约束：液态金属只做小面积点缀——大标题不用金属渐变，首页只有极淡的环境光
    expect(
        "headline is plain text, not a metal gradient",
        browse("js", f"({computed})('.hero__title', 'backgroundImage') + ' / ' + ({computed})('.hero__title', 'color')"),
        "none / rgb(242, 243, 245)",
    )
    expect(
        "hero ambience stays faint",
        browse("js", f"getComputedStyle(document.querySelector('.hero__metal'), '::before').backgroundImage.includes('0.055')"),
        "true",
    )
    expect(
        "no large blurred glow on the homepage",
        browse("js", "[...document.querySelectorAll('.hero *')].every(e => getComputedStyle(e).filter === 'none')"),
        "true",
    )

    if FAILURES:
        print(f"{len(FAILURES)} page check(s) failed")
        return 1
    print("PAGES OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
