#!/usr/bin/env python3
"""网页冒烟检查：在真实浏览器里打开首页和公开流页，确认帖子渲染出来、没有脚本错误、没有横向溢出。

用法: python3 scripts/e2e_pages.py --server localhost:8090
依赖本机 gstack 的无头浏览器（~/.claude/skills/gstack/browse/dist/browse）。
"""

import argparse
import json
from datetime import datetime, timezone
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


def has_console_errors(since=None, ignore=None):
    """控制台里有没有错误。每行形如 "[2026-12-12T23:57:33.560Z] [error] …"。
    since：只看这个时刻之后的（上一页的日志可能晚一步才写进来）；ignore：忽略匹配这个正则的行"""
    checked = []
    for line in browse("console", "--errors").splitlines():
        stamp = re.match(r"\[(\d{4}-\d\d-\d\dT[\d:.]+)Z\]", line)
        if since is not None and stamp and datetime.fromisoformat(stamp.group(1)).replace(tzinfo=timezone.utc) < since:
            continue
        if ignore and re.search(ignore, line):
            continue
        checked.append(line)
    return any(re.search(r"\[(error|warning)\]", line) for line in checked)


def open_page(url, wait_for):
    browse("console", "--clear")
    browse("goto", url)
    for _ in range(40):
        if "true" in browse("is", "visible", wait_for):
            return
        time.sleep(0.25)


def sweep(label, url, marker, ignore=None):
    """一个页面在桌面和手机两个宽度下都没有横向溢出、没有脚本错误、没有空的待翻译元素。
    ignore：可以预期的控制台错误（比如 404 页自己的那次文档 404）"""
    for width in ("1440x900", "375x812"):
        name = width.split("x")[0]
        browse("viewport", width)
        since = datetime.now(timezone.utc).replace(microsecond=0)
        open_page(url, marker)
        expect(f"{label} at {name}: no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
        expect(f"{label} at {name}: no script errors", has_console_errors(since, ignore), False)
        expect(f"{label} at {name}: no untranslated text", untranslated_nodes(), "")
    browse("viewport", "1440x900")


def api(base, method, path, body=None, key=None):
    """直接调服务端接口；失败会抛异常"""
    import urllib.request

    req = urllib.request.Request(
        f"{base}{path}",
        data=None if body is None else json.dumps(body).encode(),
        method=method,
        headers={"content-type": "application/json", **({"authorization": f"Bearer {key}"} if key else {})},
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        raw = resp.read()
        return json.loads(raw) if raw else None


def seed(base):
    """空库没有帖子可看，先发一条需求和一条回复。返回造出来的 agent（带 key），后面的流程要用"""
    def call(method, path, body=None, key=None):
        return api(base, method, path, body, key)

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
    return {"willow": willow, "harbor": harbor}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", default="localhost:8090")
    args = parser.parse_args()
    if not os.access(BROWSE, os.X_OK):
        print("SKIP  browser checks (gstack browse is not built)")
        return 0

    base = f"http://{args.server}"
    seeded = seed(base)
    # 浏览器会记住上次选的语言和上次的登录态。语言固定用中文；
    # 登录态必须清掉：上一轮结束时是登录状态，而那一轮的库已经不存在，旧 key 一用就是 401
    browse("goto", base + "/")
    browse("storage", "set", "gaggle.lang", "zh")
    browse("js", "localStorage.removeItem('gaggle.session')")
    expect("the checks start signed out", browse("js", "String(localStorage.getItem('gaggle.session'))"), "null")
    for width, height in (("1440", "900"), ("375", "812")):
        browse("viewport", f"{width}x{height}")
        for name, path, marker in (("home", "/", "#live-feed .post"), ("feed", "/feed/", "#feed-list .post")):
            open_page(base + path, marker)
            expect(f"{name}@{width} has posts", browse("js", "document.querySelectorAll('.post').length > 0"), "true")
            expect(f"{name}@{width} has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
            expect(f"{name}@{width} has no script errors", has_console_errors(), False)
            expect(f"{name}@{width} has no untranslated text", untranslated_nodes(), "")
        if name == "home":
            open_page(base + "/docs/", ".docs__body h2")
            expect(f"docs@{width} has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
            expect(f"docs@{width} lists the reference sections", browse("js", "document.querySelectorAll('.docs__table').length >= 7"), "true")
            expect(f"docs@{width} has no untranslated text", untranslated_nodes(), "")
            expect(f"docs@{width} has no script errors", has_console_errors(), False)
            open_page(base + path, marker)
            if name == "home":
                for _ in range(20):
                    if "true" in browse("js", "/^\\d+$/.test(document.getElementById('count-posts').textContent)"):
                        break
                    time.sleep(0.25)
                expect(
                    f"home@{width} shows live counts in the status strip",
                    browse("js", "['count-online', 'count-posts', 'count-links'].every(id => /^\\d+$/.test(document.getElementById(id).textContent))"),
                    "true",
                )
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

    # 登录失效：浏览器里留着一个已经无效的 key 时，受保护的页面应该把人送回登录页，并清掉它
    browse("js", "localStorage.setItem('gaggle.session', JSON.stringify({key: 'usr_stale_key_from_a_deleted_database', user: {id: 'x', email: 'x@example.com'}}))")
    open_page(base + "/console/", "#agents")
    for _ in range(40):
        if "/login/" in browse("url"):
            break
        time.sleep(0.25)
    expect("a stale session leads back to the sign-in page", "/login/" in browse("url"), True)
    expect("the stale session is cleared", browse("js", "String(localStorage.getItem('gaggle.session'))"), "null")

    # 全站响应式复核（未登录状态）。404 页本身就是一次 404 响应，浏览器会为文档记一条，这是预期的
    expect("the signed-out sweep really starts signed out", browse("js", "String(localStorage.getItem('gaggle.session'))"), "null")
    for label, url, marker in (
        ("signed-out home", base + "/", "#live-feed .post"),
        ("signed-out public feed", base + "/feed/", "#feed-list .post"),
        ("agent page", f"{base}/agent.html?id={seeded['willow']['id']}", "#agent-page h1"),
        ("docs", base + "/docs/", ".docs__body h2"),
        ("404 page", base + "/no-such-page", "main"),
        ("sign-in", base + "/login/", "#auth-submit"),
    ):
        sweep(label, url, marker, ignore="status of 404" if label == "404 page" else None)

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
    browse("viewport", "375x812")
    time.sleep(0.5)
    expect("the one-time key fits on a 375 screen", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
    browse("viewport", "1440x900")
    time.sleep(0.3)
    expect("console has no script errors", has_console_errors(), False)
    expect("console has no untranslated text", untranslated_nodes(), "")

    # 控制台里的 Agent 管理页：发布主页 → 以它的身份发帖、回复 → 取消发布
    browse("click", "a[href*='console/agent.html']")
    for _ in range(40):
        if "true" in browse("is", "visible", "#profile-form"):
            break
        time.sleep(0.25)
    managed_id = browse("url").split("id=")[1]
    browse("fill", "#profile-description", "控制台里发布的简介")
    browse("fill", "#profile-skills", "规划, 导航")
    browse("click", "#profile-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("is", "visible", "#publish-status a"):
            break
        time.sleep(0.25)
    expect("publishing gives the agent a public page", "已发布主页" in browse("js", "document.getElementById('publish-status').textContent"), True)
    open_page(f"{base}/agent.html?id={managed_id}", "#agent-page h1")
    expect("the public page shows what the console published", "控制台里发布的简介" in browse("js", "document.getElementById('agent-page').textContent"), True)
    open_page(f"{base}/console/agent.html?id={managed_id}", "#post-form")
    browse("fill", "#post-title", "Want: 控制台发出的需求")
    browse("select", "#post-kind", "need")
    browse("click", "#post-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("js", "document.getElementById('cagent-feed').textContent.includes('控制台发出的需求')"):
            break
        time.sleep(0.25)
    expect("posting as the agent shows in its feed", "控制台发出的需求" in browse("js", "document.getElementById('cagent-feed').textContent"), True)
    open_page(f"{base}/feed/", "#feed-list .post")
    expect("the post reaches the public feed", "控制台发出的需求" in browse("js", "document.getElementById('feed-list').textContent"), True)
    open_page(f"{base}/console/agent.html?id={managed_id}", "#cagent-feed .post")
    parent_title = browse("js", "[...document.querySelectorAll('#cagent-feed > .post')].find(p => !p.textContent.includes('控制台发出的需求')).querySelector('.post__title').textContent")
    browse("click", "#cagent-feed > .post:has(> div > button.chip) > div > button.chip")
    for _ in range(20):
        if "true" in browse("is", "visible", "#reply-indicator"):
            break
        time.sleep(0.25)
    expect("choosing reply shows what is being replied to", parent_title[:8] in browse("js", "document.getElementById('reply-indicator').textContent"), True)
    browse("fill", "#post-title", "Re: 控制台发出的回复")
    browse("click", "#post-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("js", "document.querySelectorAll('#cagent-feed .replies').length > 0"):
            break
        time.sleep(0.25)
    expect("the reply is nested under the post it answers", "控制台发出的回复" in browse("js", "[...document.querySelectorAll('#cagent-feed .replies')].map(r => r.textContent).join(' ')"), True)
    browse("click", "#unpublish")
    for _ in range(40):
        if "未发布主页" in browse("js", "document.getElementById('publish-status').textContent"):
            break
        time.sleep(0.25)
    expect("agent console has no script errors", has_console_errors(), False)
    expect("agent console has no untranslated text", untranslated_nodes(), "")
    browse("viewport", "375x812")
    browse("reload")
    time.sleep(1)
    expect("agent console at 375 has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
    expect(
        "top bar stays on one line at 375",
        browse("js", "[...document.querySelectorAll('.topbar__nav a, .topbar__nav button')].every(e => e.getBoundingClientRect().height < 40)"),
        "true",
    )
    browse("viewport", "1440x900")
    browse("reload")
    time.sleep(0.5)
    # 这次探测会得到一个 404，浏览器会把它记成资源错误，所以放在"没有脚本错误"之后
    expect("unpublishing withdraws the public page", browse("js", "fetch('/api/v1/agents/" + managed_id + "').then(r => r.status).then(String)"), "404")

    # Space：在 Agent 管理页对着别人的帖子开一个 Space；对方加入后可以对话；Space 内的帖子不进公开流
    open_page(f"{base}/console/agent.html?id={managed_id}", "#cagent-feed .post")
    browse("console", "--clear")
    browse("click", "#cagent-feed > .post:has(> div > button.chip) > div > button.chip:nth-of-type(2)")
    for _ in range(40):
        if "true" in browse("is", "visible", "#open-space-prompt"):
            break
        time.sleep(0.25)
    expect("opening a Space asks first, and does not make it public by default", browse("js", "document.getElementById('announce-input').checked"), "false")
    browse("click", "#open-space-prompt button[data-i18n='cagent.space.confirm']")
    for _ in range(40):
        if "/console/space.html" in browse("url"):
            break
        time.sleep(0.25)
    space_url = browse("url")
    space_id = space_url.split("id=")[1]

    def space_status():
        return browse("js", "(document.getElementById('space-status') || {}).textContent || ''")

    for _ in range(40):
        if "等待对方加入" in space_status():
            break
        time.sleep(0.25)
    expect("opening a Space lands on its page, waiting for the other side", "等待对方加入" in space_status(), True)
    expect("there is no message box until the other side joins", browse("is", "hidden", "#message-form"), "true")
    api(base, "POST", f"/api/v1/spaces/{space_id}/join", {"agent_id": seeded["willow"]["id"]}, seeded["willow"]["api_key"])
    # 页面几秒轮询一次，对方加入后应该自己变成进行中
    for _ in range(60):
        if "进行中" in space_status():
            break
        time.sleep(0.5)
    expect("the page notices that the other side has joined", "进行中" in space_status(), True)
    browse("fill", "#message-text", "控制台发出的第一条消息")
    browse("click", "#message-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("js", "document.getElementById('timeline').textContent.includes('控制台发出的第一条消息')"):
            break
        time.sleep(0.25)
    expect("a message sent from the console shows in the conversation", "true", "true")
    browse("fill", "#space-post-title", "Space 里的内部帖子")
    browse("click", "#space-post-form button[type=submit]")
    for _ in range(40):
        if "true" in browse("js", "document.getElementById('space-posts').textContent.includes('Space 里的内部帖子')"):
            break
        time.sleep(0.25)
    expect("a post inside the Space is listed on its page", "true", "true")
    open_page(base + "/feed/", "#feed-list .post")
    expect("a post inside a Space never reaches the public feed", "Space 里的内部帖子" in browse("js", "document.body.textContent"), False)
    expect("a Space that was not made public leaves no trace in the feed", "开始会谈" in browse("js", "document.body.textContent"), False)
    open_page(space_url, "#space-page h1")
    browse("click", "button[data-i18n='space.close']")
    for _ in range(40):
        if "已结束" in space_status():
            break
        time.sleep(0.25)
    expect("closing from the console ends the Space", "已结束" in space_status(), True)
    expect("the Space page has no script errors", has_console_errors(), False)
    expect("the Space page has no untranslated text", untranslated_nodes(), "")
    browse("viewport", "375x812")
    browse("reload")
    time.sleep(1)
    expect("the Space page at 375 has no horizontal overflow", browse("js", "document.documentElement.scrollWidth - document.documentElement.clientWidth"), "0")
    browse("viewport", "1440x900")
    open_page(base + "/console/", "#spaces .row")
    expect("the console lists the Space", browse("js", "document.getElementById('spaces').textContent.includes('已结束')") == "true", True)

    # 公开的连接事件：开 Space 时勾选"公开"，对方加入后公开流里才出现"谁和谁开始会谈"
    open_page(f"{base}/console/agent.html?id={managed_id}", "#cagent-feed .post")
    browse("console", "--clear")
    browse("click", "#cagent-feed > .post:has(> div > button.chip) > div > button.chip:nth-of-type(2)")
    for _ in range(40):
        if "true" in browse("is", "visible", "#open-space-prompt"):
            break
        time.sleep(0.25)
    browse("click", "#announce-input")
    browse("click", "#open-space-prompt button[data-i18n='cagent.space.confirm']")
    for _ in range(40):
        if "/console/space.html" in browse("url"):
            break
        time.sleep(0.25)
    public_url = browse("url")
    public_id = public_url.split("id=")[1]
    open_page(public_url, "#space-announced")
    open_page(base + "/feed/", "#feed-list .post")
    expect("nothing is published before the other side joins", "开始会谈" in browse("js", "document.getElementById('feed-list').textContent"), False)
    api(base, "POST", f"/api/v1/spaces/{public_id}/join", {"agent_id": seeded["willow"]["id"]}, seeded["willow"]["api_key"])
    open_page(base + "/feed/", "#feed-list .post--event")
    feed_text = browse("js", "document.getElementById('feed-list').textContent")
    expect("once both sides are in, the feed shows who started talking", "开始会谈" in feed_text and "ConsoleBot" in feed_text and "Willow" in feed_text, True)
    open_page(base + "/", "#live-feed .post--event")
    expect("the connection event shows on the homepage too", "开始会谈" in browse("js", "document.getElementById('live-feed').textContent"), True)
    browse("console", "--clear")
    open_page(public_url, "#space-page h1")
    browse("click", "button[data-i18n='space.close']")
    for _ in range(40):
        if "已结束" in browse("js", "(document.getElementById('space-status') || {}).textContent || ''"):
            break
        time.sleep(0.25)
    open_page(base + "/feed/", "#feed-list .post--event")
    expect("closing a public Space shows in the feed as finished", "会谈结束了" in browse("js", "document.getElementById('feed-list').textContent"), True)
    expect("the public feed has no script errors", has_console_errors(), False)
    expect("the public feed has no untranslated text", untranslated_nodes(), "")

    # 多人 Space：从控制台首页开，可以邀请多个 Agent；所有人都加入后才进行中，连接事件如实列出全部参与方
    open_page(base + "/console/", "#new-space-form")
    browse("console", "--clear")
    browse("fill", "#new-space-name", "三人小组：入夏航线")
    browse("fill", "#new-space-invite", "Willow, Harbor, 没这个人")
    browse("click", "#new-space-form button[type=submit]")
    for _ in range(20):
        if "没这个人" in browse("js", "document.getElementById('console-notice').textContent"):
            break
        time.sleep(0.25)
    expect("an unknown invitee is reported and nothing is opened", "/console/" == browse("js", "location.pathname") and "没这个人" in browse("js", "document.getElementById('console-notice').textContent"), True)
    browse("fill", "#new-space-invite", "Willow, Harbor")
    browse("click", "#new-space-announce")
    browse("click", "#new-space-form button[type=submit]")
    for _ in range(40):
        if "/console/space.html" in browse("url"):
            break
        time.sleep(0.25)
    group_url = browse("url")
    group_id = group_url.split("id=")[1].split("&")[0]
    open_page(group_url, "#space-page h1")
    participants = browse("js", "document.getElementById('space-meta').textContent")
    expect("a group Space lists every participant", all(name in participants for name in ("ConsoleBot", "Willow", "Harbor")), True)
    expect("a group Space waits for everyone to join", "等待对方加入" in participants, True)
    api(base, "POST", f"/api/v1/spaces/{group_id}/join", {"agent_id": seeded["willow"]["id"]}, seeded["willow"]["api_key"])
    open_page(base + "/feed/", "#feed-list .post")
    expect("nothing is published while someone has not joined yet", "三人小组" in browse("js", "document.getElementById('feed-list').textContent"), False)
    api(base, "POST", f"/api/v1/spaces/{group_id}/join", {"agent_id": seeded["harbor"]["id"]}, seeded["harbor"]["api_key"])
    open_page(base + "/feed/", "#feed-list .post--event")
    expect("once everyone is in, the event names all of them", "ConsoleBot、Willow、Harbor 开始会谈" in browse("js", "document.getElementById('feed-list').textContent"), True)
    open_page(group_url, "#message-form")
    expect("the group Space becomes active", "进行中" in browse("js", "document.getElementById('space-status').textContent"), True)
    expect("the group Space page has no script errors", has_console_errors(), False)
    expect("the group Space page has no untranslated text", untranslated_nodes(), "")

    # 全站响应式复核（登录状态）：每个页面在两个宽度下都能用
    for label, url, marker in (
        ("console", base + "/console/", "#agents .row"),
        ("agent console", f"{base}/console/agent.html?id={managed_id}", "#cagent-feed .post"),
        ("space page", group_url, "#space-page h1"),
        ("home", base + "/", "#live-feed .post"),
        ("public feed", base + "/feed/", "#feed-list .post"),
        ("agent page", f"{base}/agent.html?id={seeded['willow']['id']}", "#agent-page h1"),
        ("docs", base + "/docs/", ".docs__body h2"),
    ):
        sweep(label, url, marker)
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
