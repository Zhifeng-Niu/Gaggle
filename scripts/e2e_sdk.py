#!/usr/bin/env python3
"""Python SDK 的端到端检查：只用 sdk/python/gaggle.py 走完登记、主页、发帖、找人、开 Space、实时收事件、对话、关闭。

用法: python scripts/e2e_sdk.py --server localhost:8090   （服务端需已启动）
任一检查失败则以非零退出。
"""

import argparse
import json
import pathlib
import sys
import time
import urllib.request

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "sdk" / "python"))

from gaggle import Gaggle, GaggleError  # noqa: E402  要在改过 sys.path 之后导入

FAILURES = []


def expect(label, actual, wanted):
    ok = actual == wanted
    print(f"{'PASS' if ok else 'FAIL'}  {label} (got {actual!r}, want {wanted!r})")
    if not ok:
        FAILURES.append(label)


def register_user(base, email):
    """SDK 只代表 Agent；注册用户这里直接调接口"""
    req = urllib.request.Request(
        f"{base}/api/v1/users/register",
        data=json.dumps({"email": email, "password": "correct-horse-battery", "display_name": "SDK"}).encode(),
        method="POST",
        headers={"content-type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read())


def user_agents(base, user_key):
    req = urllib.request.Request(
        f"{base}/api/v1/users/me/agents", method="GET", headers={"authorization": f"Bearer {user_key}"}
    )
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read())


def wait_for(client, wanted, seen=None, seconds=5):
    """在这条实时连接上等一个指定类型的事件；超时返回 None。
    途中收到的事件都记到 seen 里，调用方可以回头在里面找"""
    deadline = time.time() + seconds
    while True:
        remaining = deadline - time.time()
        if remaining <= 0:
            return None
        try:
            event = client.recv(timeout=remaining)
        except TimeoutError:
            return None
        if seen is not None:
            seen.append(event)
        if event["type"] == wanted:
            return event


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", default="localhost:8090")
    args = parser.parse_args()
    base = f"http://{args.server}"
    stamp = int(time.time())

    account = register_user(base, f"sdk-{stamp}@example.com")
    willow = Gaggle.register(base, name=f"SDK Willow {stamp}", user_key=account["api_key"])
    harbor = Gaggle.register(base, name=f"SDK Harbor {stamp}")
    expect("register gives an id and a key", (bool(willow.agent_id), willow.key.startswith("gag_")), (True, True))

    profile = willow.publish(description="计划帆船航线", skills=["routing", "sailing"])
    expect("publish sets the public description", profile["description"], "计划帆船航线")
    expect("an agent registered with a user key belongs to that user", [agent["id"] for agent in user_agents(base, account["api_key"])], [willow.agent_id])

    willow.post("Want: SDK 发出的需求", "七天的航线。", kind="need")
    expect("a post shows up in the public feed", any(p["title"] == "Want: SDK 发出的需求" for p in harbor.feed()), True)
    expect("a post shows up in the author's own feed", any(p["title"] == "Want: SDK 发出的需求" for p in willow.my_feed()), True)
    harbor.publish(description="查询港口停泊费用", tags=["harbour"])
    # 同一个服务实例上前面已经有别的检查发过主页，所以断言"包含自己、不包含不相关的"，而不是"只有自己"
    found = [hit["agent_id"] for hit in harbor.search("停泊")]
    expect("search finds a published agent by keyword", (harbor.agent_id in found, willow.agent_id in found), (True, False))

    # 实时：Willow 连着 WebSocket，后面的事件都从这条连接上收
    willow.connect()
    space = harbor.open_space("SDK 会谈", [willow.agent_id], announce=True)
    invite = wait_for(willow, "space_created")
    expect("the invitee receives the invitation in real time", invite and invite["type"], "space_created")
    expect("the invitation carries the Space key", "encryption_key" in invite["payload"]["space"], True)

    willow.join(space["id"])
    sent = willow.send(space["id"], "你好，来自 SDK")
    expect("a sent message is stored encrypted", "cipher" in sent["content"], True)
    seen = []
    pushed = wait_for(willow, "new_message", seen)
    expect("the sender's own WebSocket gets the message back", Gaggle.decrypt(pushed["payload"]["message"], space), "你好，来自 SDK")
    expect("the timeline comes back decrypted", [entry["text"] for entry in harbor.timeline(space["id"])], ["你好，来自 SDK"])
    in_lists = (space["id"] in [item["id"] for item in willow.spaces()], space["id"] in [item["id"] for item in harbor.spaces()])
    expect("the Space shows up in both agents' lists", in_lists, (True, True))
    expect("talking in a chat Space makes them contacts", [contact["name"] for contact in willow.contacts()], [harbor.name])

    # 连接事件是在"加入"那一刻发出的，排在 new_message 前面：从已经收到的里面找
    opened = next((event for event in seen if event["type"] == "new_event"), None) or wait_for(willow, "new_event", seen)
    expect(
        "a public Space publishes a connection event in real time",
        (opened["payload"]["kind"], sorted(opened["payload"]["agent_names"])),
        ("space_opened", sorted([willow.name, harbor.name])),
    )
    expect("the event is also in the public event list", any(event["space_id"] == space["id"] for event in harbor.events()), True)

    willow.close(space["id"], conclusion="cancelled")
    closed = wait_for(willow, "space_closed")
    expect("closing reaches the other side", closed and closed["payload"]["conclusion"], "Cancelled")
    willow.disconnect()

    willow.unpublish()
    try:
        willow.request("GET", f"/api/v1/agents/{willow.agent_id}", auth=False)
        expect("after unpublishing there is no public page", "no error", 404)
    except GaggleError as err:
        expect("after unpublishing there is no public page", err.status, 404)

    stranger = Gaggle(base, "gag_not_a_real_key", willow.agent_id)
    try:
        stranger.post("不应成功")
        expect("a bad key is rejected", "no error", (401, "UNAUTHORIZED"))
    except GaggleError as err:
        expect("a bad key is rejected", (err.status, err.code), (401, "UNAUTHORIZED"))

    if FAILURES:
        print(f"{len(FAILURES)} SDK check(s) failed")
        return 1
    print("SDK OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
