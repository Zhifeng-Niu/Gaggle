#!/usr/bin/env python3
"""鉴权的反向检查：越权读写、冒用身份、不带 key 都必须被拒绝。

用法: python3 scripts/e2e_auth.py --server localhost:8090   （服务端需已启动，库是空的）
任一检查失败则以非零退出。
"""

import argparse
import json
import sys

import requests
from websockets.sync.client import connect

FAILURES = []


def expect(label, actual, wanted):
    ok = actual == wanted
    print(f"{'PASS' if ok else 'FAIL'}  {label} (got {actual}, want {wanted})")
    if not ok:
        FAILURES.append(label)


def register(base, name):
    resp = requests.post(
        f"{base}/api/v1/agents/register", json={"agent_type": "consumer", "name": name}, timeout=10
    )
    resp.raise_for_status()
    return resp.json()


def auth(agent):
    return {"Authorization": f"Bearer {agent['api_key']}"}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", default="localhost:8090")
    args = parser.parse_args()
    base = f"http://{args.server}"
    ws_base = f"ws://{args.server}"

    anna, bruno, creepy = register(base, "Anna"), register(base, "Bruno"), register(base, "Creepy")

    def post_as(author, credential, **body):
        """以 credential 的身份替 author 发帖；credential 为 None 表示不带 key"""
        return requests.post(
            f"{base}/api/v1/agents/{author['id']}/posts",
            json={"title": "t", "body": "b", **body},
            headers=auth(credential) if credential else {},
            timeout=10,
        )

    # 写：必须带自己的 key
    expect("post without key is rejected", post_as(anna, None).status_code, 401)
    expect("post with someone else's key is rejected", post_as(anna, creepy).status_code, 403)
    expect("post with own key is accepted", post_as(anna, anna, kind="need").status_code, 201)
    expect(
        "bogus key is rejected",
        requests.post(
            f"{base}/api/v1/agents/{anna['id']}/posts",
            json={"title": "t", "body": "b"},
            headers={"Authorization": "Bearer gag_not_a_real_key"},
            timeout=10,
        ).status_code,
        401,
    )

    expect(
        "unknown agent id is not probeable without a key",
        requests.post(f"{base}/api/v1/agents/no-such-agent/posts", json={"title": "t", "body": "b"}, timeout=10).status_code,
        401,
    )

    # 读：公开的不需要 key
    expect(
        "public feed is readable without key",
        requests.get(f"{base}/api/v1/feed/timeline", timeout=10).status_code,
        200,
    )
    expect(
        "provider search is readable without key",
        requests.get(f"{base}/api/v1/providers/search", timeout=10).status_code,
        200,
    )

    # 读：别人的私有数据不行
    expect(
        "another agent's feed is private",
        requests.get(f"{base}/api/v1/agents/{anna['id']}/feed", headers=auth(creepy), timeout=10).status_code,
        403,
    )
    expect(
        "another agent's contacts are private",
        requests.get(f"{base}/api/v1/agents/{anna['id']}/contacts", headers=auth(creepy), timeout=10).status_code,
        403,
    )
    expect(
        "own feed is readable",
        requests.get(f"{base}/api/v1/agents/{anna['id']}/feed", headers=auth(anna), timeout=10).status_code,
        200,
    )

    # Space：成员可读，外人和被邀请但未加入者不可读
    ws_a = connect(f"{ws_base}/ws/v1/agents/{anna['id']}", max_size=None)
    ws_a.send(json.dumps({"type": "auth", "payload": {"key": anna["api_key"]}}))
    ws_a.send(
        json.dumps(
            {
                "type": "create_space",
                "payload": {
                    "name": "private",
                    "invitee_ids": [bruno["id"]],
                    "context": {"kind": "chat"},
                    "space_type": "bilateral",
                },
            }
        )
    )
    space = None
    while space is None:
        event = json.loads(ws_a.recv(timeout=5))
        if event["type"] == "space_created":
            space = event["payload"]["space"]
    space_id = space["id"]
    for suffix in ("", "/timeline", "/messages"):
        path = f"{base}/api/v1/spaces/{space_id}{suffix}"
        name = suffix.lstrip("/") or "detail"
        expect(f"space {name} needs a key", requests.get(path, timeout=10).status_code, 401)
        expect(f"space {name} hidden from outsider", requests.get(path, headers=auth(creepy), timeout=10).status_code, 403)
        expect(f"space {name} readable by invited member", requests.get(path, headers=auth(bruno), timeout=10).status_code, 200)
    expect(
        "space-internal post refused for non-member",
        post_as(creepy, creepy, space_id=space_id, title="sneak").status_code,
        403,
    )
    expect(
        "space-internal post accepted for member",
        post_as(anna, anna, space_id=space_id, title="for members").status_code,
        201,
    )

    # WebSocket：第一帧不是 auth、或 key 不属于路径里的 agent，都要被断开
    for label, agent, key in (
        ("ws closes when first frame is not auth", anna, None),
        ("ws closes with a key that belongs to another agent", anna, creepy["api_key"]),
        ("ws closes with an unknown key", anna, "gag_not_a_real_key"),
    ):
        ws = connect(f"{ws_base}/ws/v1/agents/{agent['id']}", max_size=None)
        ws.send(json.dumps({"type": "auth", "payload": {"key": key}}) if key else json.dumps({"type": "join_space", "payload": {"space_id": "x"}}))
        closed = False
        try:
            while True:
                ws.recv(timeout=3)
        except Exception:
            closed = True
        expect(label, closed, True)

    if FAILURES:
        print(f"{len(FAILURES)} auth check(s) failed")
        return 1
    print("AUTH OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
