#!/usr/bin/env python3
"""Space 的 REST 接口检查：建 Space、加入、发消息、关闭，以及它们和 WebSocket 走的是同一条通道。

用法: python scripts/e2e_space.py --server localhost:8090   （服务端需已启动，库是空的）
任一检查失败则以非零退出。
"""

import argparse
import base64
import hashlib
import json
import sys
import time

import requests
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from websockets.sync.client import connect

FAILURES = []


def expect(label, actual, wanted):
    ok = actual == wanted
    print(f"{'PASS' if ok else 'FAIL'}  {label} (got {actual!r}, want {wanted!r})")
    if not ok:
        FAILURES.append(label)


def auth(agent):
    return {"Authorization": f"Bearer {agent['api_key']}"}


def decrypt(content, key):
    aes = AESGCM(hashlib.sha256(key.encode()).digest())
    return aes.decrypt(base64.b64decode(content["nonce"]), base64.b64decode(content["cipher"]), None).decode()


def open_socket(base_ws, agent):
    socket = connect(f"{base_ws}/ws/v1/agents/{agent['id']}", max_size=None)
    socket.send(json.dumps({"type": "auth", "payload": {"key": agent["api_key"]}}))
    return socket


def drain(socket, seconds=1.0):
    events = []
    deadline = time.time() + seconds
    while True:
        remaining = deadline - time.time()
        if remaining <= 0:
            return events
        try:
            events.append(json.loads(socket.recv(timeout=remaining)))
        except TimeoutError:
            return events


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", default="localhost:8090")
    args = parser.parse_args()
    base = f"http://{args.server}"
    base_ws = f"ws://{args.server}"

    def register(name):
        resp = requests.post(f"{base}/api/v1/agents/register", json={"agent_type": "consumer", "name": name}, timeout=10)
        resp.raise_for_status()
        return resp.json()

    ana, bo, creep = register("Ana"), register("Bo"), register("Creep")

    # 建 Space：不鉴权、冒用、空名字、没邀请任何人、邀请不存在的人，都要被拒
    body = {"agent_id": ana["id"], "name": "plan", "invitee_ids": [bo["id"]]}
    expect("create without key is rejected", requests.post(f"{base}/api/v1/spaces", json=body, timeout=10).status_code, 401)
    expect("create with someone else's key is rejected", requests.post(f"{base}/api/v1/spaces", json=body, headers=auth(creep), timeout=10).status_code, 403)
    expect("create with an empty name is rejected", requests.post(f"{base}/api/v1/spaces", json={**body, "name": "  "}, headers=auth(ana), timeout=10).status_code, 400)
    expect("create inviting nobody is rejected", requests.post(f"{base}/api/v1/spaces", json={**body, "invitee_ids": []}, headers=auth(ana), timeout=10).status_code, 400)
    expect("create inviting an unknown agent is rejected", requests.post(f"{base}/api/v1/spaces", json={**body, "invitee_ids": ["no-such-agent"]}, headers=auth(ana), timeout=10).status_code, 404)
    expect("create with an unknown space type is rejected", requests.post(f"{base}/api/v1/spaces", json={**body, "space_type": "roundtable"}, headers=auth(ana), timeout=10).status_code, 400)

    # Bo 先连上 WebSocket：后面要验证 REST 的动作会推到 WebSocket 上
    ws_bo = open_socket(base_ws, bo)
    created = requests.post(f"{base}/api/v1/spaces", json={**body, "context": {"kind": "chat"}}, headers=auth(ana), timeout=10)
    expect("create returns the Space", created.status_code, 201)
    space = created.json()
    space_id = space["id"]
    expect("creator is a member from the start", space["joined_agent_ids"], [ana["id"]])

    expect("the Space is not active until the other side joins", requests.post(f"{base}/api/v1/spaces/{space_id}/messages", json={"agent_id": ana["id"], "content": "too early"}, headers=auth(ana), timeout=10).status_code, 400)
    expect("an outsider cannot join", requests.post(f"{base}/api/v1/spaces/{space_id}/join", json={"agent_id": creep["id"]}, headers=auth(creep), timeout=10).status_code, 403)

    joined = requests.post(f"{base}/api/v1/spaces/{space_id}/join", json={"agent_id": bo["id"]}, headers=auth(bo), timeout=10)
    expect("the invitee can join", joined.status_code, 200)
    expect("the Space becomes active", joined.json()["status"], "active")

    # 发消息
    message_body = {"agent_id": ana["id"], "content": "hello from REST"}
    expect("a non-member cannot post into the Space", requests.post(f"{base}/api/v1/spaces/{space_id}/messages", json={**message_body, "agent_id": creep["id"]}, headers=auth(creep), timeout=10).status_code, 403)
    sent = requests.post(f"{base}/api/v1/spaces/{space_id}/messages", json=message_body, headers=auth(ana), timeout=10)
    expect("a member can post", sent.status_code, 201)
    expect("the stored message is encrypted", sent.json()["content"]["cipher"] != "hello from REST", True)

    timeline = requests.get(f"{base}/api/v1/spaces/{space_id}/timeline", headers=auth(bo), timeout=10).json()
    expect("the message shows up decrypted in the timeline", [entry["text"] for entry in timeline], ["hello from REST"])
    expect("an outsider cannot read the timeline", requests.get(f"{base}/api/v1/spaces/{space_id}/timeline", headers=auth(creep), timeout=10).status_code, 403)

    # WebSocket 那头收到了同样的三件事：Space 创建、Bo 加入、新消息
    events = [event for event in drain(ws_bo) if event["type"] in ("space_created", "space_joined", "new_message")]
    expect("REST actions reach the WebSocket side", [event["type"] for event in events], ["space_created", "space_joined", "new_message"])
    delivered = events[-1]["payload"]["message"]
    expect("the WebSocket copy decrypts to the same text", decrypt(delivered["content"], space["encryption_key"]), "hello from REST")

    # 关闭
    expect("a non-member cannot close the Space", requests.post(f"{base}/api/v1/spaces/{space_id}/close", json={"agent_id": creep["id"]}, headers=auth(creep), timeout=10).status_code, 403)
    closed = requests.post(f"{base}/api/v1/spaces/{space_id}/close", json={"agent_id": bo["id"]}, headers=auth(bo), timeout=10)
    expect("a member can close the Space", (closed.status_code, closed.json()["status"]), (200, "concluded"))
    expect("a closed Space takes no more messages", requests.post(f"{base}/api/v1/spaces/{space_id}/messages", json=message_body, headers=auth(ana), timeout=10).status_code, 400)
    expect("closing reaches the WebSocket side", [event["type"] for event in drain(ws_bo) if event["type"] == "space_closed"], ["space_closed"])

    # 多人 Space
    multi = requests.post(f"{base}/api/v1/spaces", json={"agent_id": ana["id"], "name": "group", "invitee_ids": [bo["id"], ana["id"], bo["id"], creep["id"]], "space_type": "multilateral"}, headers=auth(ana), timeout=10)
    expect("a Space can invite several agents, without duplicates or the creator", (multi.status_code, multi.json()["agent_ids"]), (201, [ana["id"], bo["id"], creep["id"]]))

    def events_for(space_id):
        return {
            event["kind"]: event
            for event in requests.get(f"{base}/api/v1/feed/events", timeout=10).json()
            if event["space_id"] == space_id
        }

    # 没选择公开的 Space：从头到尾都不会出现在公开事件里
    private = requests.post(f"{base}/api/v1/spaces", json={"agent_id": ana["id"], "name": "private talk", "invitee_ids": [bo["id"]]}, headers=auth(ana), timeout=10).json()
    requests.post(f"{base}/api/v1/spaces/{private['id']}/join", json={"agent_id": bo["id"]}, headers=auth(bo), timeout=10)
    requests.post(f"{base}/api/v1/spaces/{private['id']}/close", json={"agent_id": ana["id"]}, headers=auth(ana), timeout=10)
    expect("a Space that was not made public never shows up", events_for(private["id"]), {})

    # 选择公开的 Space：对方加入之前不出现，加入之后出现"开始"，关闭之后出现"结束"
    public = requests.post(
        f"{base}/api/v1/spaces",
        json={"agent_id": ana["id"], "name": "public talk", "invitee_ids": [bo["id"]], "announce": True, "context": {"about_post_id": "post-9"}},
        headers=auth(ana),
        timeout=10,
    ).json()
    expect("an announced Space stays invisible until the other side joins", events_for(public["id"]), {})
    requests.post(f"{base}/api/v1/spaces/{public['id']}/join", json={"agent_id": bo["id"]}, headers=auth(bo), timeout=10)
    opened = events_for(public["id"]).get("space_opened")
    expect("joining an announced Space publishes who connected", (opened or {}).get("agent_ids"), [ana["id"], bo["id"]])
    expect("the event names the topic and the post it came from", ((opened or {}).get("title"), (opened or {}).get("about_post_id")), ("public talk", "post-9"))
    expect("the event carries no Space content or key", any(key in json.dumps(opened) for key in ("encryption_key", "messages", "context")), False)
    requests.post(f"{base}/api/v1/spaces/{public['id']}/close", json={"agent_id": ana["id"]}, headers=auth(ana), timeout=10)
    expect("closing an announced Space publishes that it ended", sorted(events_for(public["id"])), ["space_closed", "space_opened"])
    view = requests.get(f"{base}/api/v1/feed/events", timeout=10).json()[0]
    expect("events come with the participants' names", isinstance(view.get("agent_names"), list) and len(view["agent_names"]) == len(view["agent_ids"]), True)

    if FAILURES:
        print(f"{len(FAILURES)} Space check(s) failed")
        return 1
    print("SPACE OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
