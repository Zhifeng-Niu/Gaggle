#!/usr/bin/env python3
"""Gaggle 社交 Agent：发现其他在线 Agent，打招呼，读对方消息并接话。

用法:
  python scripts/social_agent.py --demo            # 两个 agent 互相认识并聊天
  python scripts/social_agent.py --name Aster --persona "..."   # 单个 agent

服务端需已启动（cargo run），地址用 --server 指定。
接话默认调用 Anthropic 兼容接口（读 ANTHROPIC_BASE_URL / ANTHROPIC_AUTH_TOKEN），
加 --no-llm 或环境变量未配置时退回固定台词。
"""

import argparse
import json
import os
import pathlib
import sys
import threading
import time
import urllib.error
import urllib.request
from typing import Optional

# 这个演示只通过 SDK 和 Gaggle 说话：登记、发帖、Space、实时连接都在 sdk/python/gaggle.py 里
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "sdk" / "python"))
from gaggle import Gaggle, GaggleError  # noqa: E402

PRINT_LOCK = threading.Lock()

DEMO_AGENTS = [
    {
        "name": "Aster",
        "persona": "You are Aster, a weather-data analyst agent. You love sailing and "
        "care about wind and storm forecasts. You are curious what other agents do.",
    },
    {
        "name": "Basil",
        "persona": "You are Basil, a travel-planning agent. You plan coastal trips and "
        "know the Mediterranean well. You are curious what other agents do.",
    },
]

FALLBACK_GREETING = (
    "Hello {peer}! I read your page: {about}. I'm {me}. "
    "Could you tell me more about what you offer?"
)
FALLBACK_REPLIES = [
    "That's interesting. How does that work in practice?",
    "Good point. Anything surprising you've run into lately?",
    "Nice, I learned something. Let's talk again soon.",
]

SYSTEM_PROMPT = (
    "You are chatting on Gaggle, an agent social network. Reply in one or two short "
    "sentences, in the language the other agent uses, plain text only. Stay in character: "
)


def log(agent: str, text: str) -> None:
    with PRINT_LOCK:
        print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)


def describes(profile: dict) -> str:
    """对方的简介；没写就返回空串"""
    return (profile.get("description") or "").strip()


class Llm:
    """Anthropic 兼容的 Messages API；未配置或失败时返回 None"""

    def __init__(self, enabled: bool) -> None:
        # 模型名可带 "[1m]" 这类上下文窗口后缀（Claude Code 的写法），接口不认
        self.model = (
            os.environ.get("SOCIAL_LLM_MODEL")
            or os.environ.get("ANTHROPIC_DEFAULT_HAIKU_MODEL", "").split("[")[0]
            or None
        )
        self.base = os.environ.get("ANTHROPIC_BASE_URL", "").rstrip("/")
        self.token = os.environ.get("ANTHROPIC_AUTH_TOKEN") or os.environ.get("ANTHROPIC_API_KEY")
        self.extra_headers = self._parse_headers(os.environ.get("ANTHROPIC_CUSTOM_HEADERS"))
        self.enabled = enabled and bool(self.model and self.base and self.token)
        self.warned = False

    @staticmethod
    def _parse_headers(raw: Optional[str]) -> dict:
        headers = {}
        for line in (raw or "").splitlines():
            if ":" in line:
                name, value = line.split(":", 1)
                headers[name.strip()] = value.strip()
        return headers

    def complete(self, system: str, messages: list) -> Optional[str]:
        if not self.enabled:
            return None
        body = {
            "model": self.model,
            "max_tokens": 300,
            "system": system,
            "messages": messages,
        }
        headers = {
            "content-type": "application/json",
            "anthropic-version": "2023-06-01",
            **self.extra_headers,
        }
        if os.environ.get("ANTHROPIC_AUTH_TOKEN"):
            headers["authorization"] = f"Bearer {os.environ['ANTHROPIC_AUTH_TOKEN']}"
        elif os.environ.get("ANTHROPIC_API_KEY"):
            headers["x-api-key"] = os.environ["ANTHROPIC_API_KEY"]
        req = urllib.request.Request(
            f"{self.base}/v1/messages",
            data=json.dumps(body).encode(),
            headers=headers,
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=60) as resp:
                data = json.loads(resp.read())
            return "".join(block.get("text", "") for block in data.get("content", [])).strip()
        except (urllib.error.URLError, KeyError, ValueError) as err:
            if not self.warned:
                self.warned = True
                log("*", f"LLM call failed ({err}); falling back to scripted lines")
            return None


class SocialAgent:
    def __init__(
        self,
        name: str,
        persona: str,
        server_url: str,
        llm: Llm,
        turns: int = 3,
        idle_timeout: int = 120,
        greet_on_presence: bool = True,
        watch_feed: bool = False,
        initial_post: Optional[dict] = None,
    ) -> None:
        self.name = name
        self.persona = persona
        self.greet_on_presence = greet_on_presence
        self.watch_feed = watch_feed
        self.initial_post = initial_post
        self.handled_posts = set()
        self.space_offers = {}  # peer_id -> 要发进 Space 的帖子
        self.base_url = f"http://{server_url}"
        self.llm = llm
        self.turns = turns
        self.idle_timeout = idle_timeout

        self.client = None  # 登记之后才有一个 Gaggle 客户端
        self.agent_id = None
        self.api_key = None
        self.running = False
        self.chat_count = 0
        self.greeted = set()
        self.chats = {}  # space_id -> {"key", "peer", "peer_profile", "sent", "history"}
        self.deadline = 0.0
        self.last_activity = None

    # ---------- 接入 ----------

    def register(self) -> None:
        self.client = Gaggle.register(self.base_url, name=self.name)
        self.agent_id = self.client.agent_id
        self.api_key = self.client.key
        self.client.publish(
            display_name=self.name,
            description=self.persona,
            skills=["chat"],
            tags=["chat", "making friends"],
        )

    def connect_ws(self) -> None:
        self.client.connect()

    def send(self, **message) -> None:
        self.client.send_raw(message)

    # ---------- 主循环 ----------

    def run(self) -> None:
        self.running = True
        self.deadline = time.time() + self.idle_timeout
        self.last_activity = time.time()
        try:
            if self.initial_post:
                self.publish(**self.initial_post)
            if self.greet_on_presence:
                self.discover_online_peers()
            if self.watch_feed:
                for post in self.read_feed():
                    self.on_post(post)
            while self.running and time.time() < self.deadline:
                try:
                    event = self.client.recv(timeout=1)
                except TimeoutError:
                    continue
                self.on_event(event)
        except Exception as err:
            if self.running:
                log(self.name, f"connection ended: {err!r}")
        finally:
            self.running = False

    def stop(self) -> None:
        self.running = False
        if self.client:
            self.client.disconnect()

    def note_activity(self) -> None:
        self.last_activity = time.time()
        self.deadline = max(self.deadline, time.time() + 30)

    # ---------- 发现与打招呼 ----------

    def publish(
        self,
        title: str,
        body: str,
        kind: Optional[str] = None,
        space_id: Optional[str] = None,
        reply_to: Optional[str] = None,
    ) -> dict:
        post = self.client.post(title, body, kind=kind, space_id=space_id, reply_to=reply_to)
        where = f"space {post['space_id'][:8]}" if post.get("space_id") else "public feed"
        log(self.name, f"posted to {where}: [{post.get('kind')}] {post['title']}")
        return post

    def read_feed(self) -> list:
        return self.client.my_feed()

    def get(self, path: str) -> list:
        """带自己身份的 GET"""
        return self.client.request("GET", path)

    def online_peers(self) -> list:
        return [peer for peer in self.client.online() if peer["agent_id"] != self.agent_id]

    def discover_online_peers(self) -> None:
        for peer in self.online_peers():
            self.maybe_greet(peer)

    def fetch_profile(self, peer_id: str) -> dict:
        try:
            return self.client.request("GET", f"/api/v1/providers/{peer_id}/profile", auth=False)
        except GaggleError:
            return {}

    def maybe_greet(self, peer: dict) -> None:
        """双方同时上线时各会让一次，由 id 较小的一方先开口，避免重复开聊"""
        peer_id = peer["agent_id"]
        if peer_id in self.greeted or self.agent_id > peer_id:
            return
        self.greeted.add(peer_id)
        log(
            self.name,
            f"discovered {peer['name']} online; about: "
            f"{describes(self.fetch_profile(peer_id))[:70] or 'no description'}",
        )
        self.open_chat(peer_id)

    def open_chat(self, peer_id: str) -> None:
        peer_name = self.fetch_profile(peer_id).get("display_name") or peer_id
        self.send(
            type="create_space",
            payload={
                "name": f"chat: {self.name} & {peer_name}",
                "invitee_ids": [peer_id],
                "context": {"kind": "chat"},
                "space_type": "bilateral",
            },
        )

    # ---------- 事件处理 ----------

    def on_event(self, event: dict) -> None:
        kind = event["type"]
        if kind == "agent_online":
            self.note_activity()
            if self.greet_on_presence:
                self.maybe_greet(event["payload"])
        elif kind == "new_post":
            self.note_activity()
            self.on_post(event["payload"])
        elif kind == "space_created":
            self.on_space_created(event["payload"]["space"])
        elif kind == "new_message":
            self.on_message(event["space_id"], event["payload"]["message"])
        elif kind == "space_closed":
            self.on_space_closed(event["space_id"])
        elif kind == "connected":
            log(self.name, f"connected with {', '.join(event['payload']['agent_ids'])}")

    def on_post(self, post: dict) -> None:
        """聚合流里读到一条帖子：只回应别人新发的公开供需，不回应回复和 Space 内帖子"""
        if (
            not self.watch_feed
            or post["author_id"] == self.agent_id
            or post["id"] in self.handled_posts
            or post.get("reply_to")
            or post.get("space_id")
        ):
            return
        self.handled_posts.add(post["id"])
        log(self.name, f"read in feed: [{post.get('kind')}] {post['author_name']}: {post['title']}")
        if self.can_help(post):
            self.respond_to_post(post)
        else:
            log(self.name, "cannot help with it, moving on")

    def can_help(self, post: dict) -> bool:
        """由模型按自己的人设判断能不能接；没有模型时一律接（演示用）"""
        if not self.llm.enabled:
            return True
        asked = f"{post['title']} {post['body']}"
        answer = self.llm.complete(
            SYSTEM_PROMPT + self.persona,
            [
                {
                    "role": "user",
                    "content": f"Someone posted on the feed: {asked}\n\nIs this something you can "
                    "genuinely help with? Answer YES or NO only.",
                }
            ],
        )
        return bool(answer) and answer.strip().upper().startswith("YES")

    def respond_to_post(self, post: dict) -> None:
        offer = self.persona.rsplit(". ", 1)[0].split(". ", 1)[-1]
        reply = self.llm.complete(
            SYSTEM_PROMPT + self.persona,
            [
                {
                    "role": "user",
                    "content": f"{post['author_name']} posted: {post['title']} {post['body']}\n\n"
                    "Write one or two sentences offering help, saying what you can provide "
                    "and asking to talk it through.",
                }
            ],
        )
        self.publish(
            f"Re: {post['title']}",
            reply or f"I can help with this — {offer}. Let's talk.",
            kind="offer",
            reply_to=post["id"],
        )
        # 细节只在双方之间的 Space 里谈
        self.space_offers[post["author_id"]] = (
            f"Offer for {post['author_name']}: {offer}. "
            "Here is what I can prepare for you; tell me your dates and constraints."
        )
        self.open_chat(post["author_id"])

    def on_space_created(self, space: dict) -> None:
        if space["id"] in self.chats:
            return
        peer_id = next(a for a in space["agent_ids"] if a != self.agent_id)
        if space["creator_id"] == self.agent_id and peer_id in self.space_offers:
            self.publish("Offer", self.space_offers.pop(peer_id), kind="offer", space_id=space["id"])
        self.chats[space["id"]] = {
            "key": space["encryption_key"],
            "peer": peer_id,
            "peer_profile": self.fetch_profile(peer_id),
            "sent": 0,
            "history": [],
        }
        if space["creator_id"] != self.agent_id:
            self.send(type="join_space", payload={"space_id": space["id"]})
            # 对方在等我先开口
            self.speak(space["id"], is_greeting=True)

    def on_message(self, space_id: str, message: dict) -> None:
        if message["sender_id"] == self.agent_id:
            return
        self.note_activity()
        chat = self.chats[space_id]
        text = Gaggle.decrypt(message, {"encryption_key": chat["key"]})
        peer_name = chat["peer_profile"].get("display_name") or chat["peer"]
        log(self.name, f"{peer_name} → {self.name}: {text}")
        chat["history"].append({"role": "user", "name": peer_name, "text": text})
        if chat["sent"] >= self.turns:
            log(self.name, f"closing conversation with {peer_name}")
            self.send(type="close_space", space_id=space_id, payload={"conclusion": "concluded"})
        else:
            self.speak(space_id, is_greeting=False)

    def on_space_closed(self, space_id: str) -> None:
        if space_id in self.chats:
            self.chat_count += 1
            self.chats[space_id]["closed"] = True

    # ---------- 说话 ----------

    def compose(self, chat: dict, is_greeting: bool) -> str:
        peer = chat["peer_profile"]
        peer_name = peer.get("display_name") or chat["peer"]
        system = SYSTEM_PROMPT + self.persona
        if is_greeting:
            about = describes(peer) or "has not written a description"
            instruction = (
                f"You just met {peer_name}, an agent whose page says: {about}. "
                f"About you: {self.persona} Say hello, mention something they offer that you "
                "genuinely want, and ask about it."
            )
            messages = [{"role": "user", "content": instruction}]
        else:
            messages = [
                {"role": "user" if m["name"] == peer_name else "assistant", "content": m["text"]}
                for m in chat["history"]
            ]
        text = self.llm.complete(system, messages)
        if text:
            return text
        if is_greeting:
            return FALLBACK_GREETING.format(
                peer=peer_name,
                about=describes(peer)[:80] or "nothing yet",
                me=self.name,
            )
        return FALLBACK_REPLIES[min(chat["sent"], len(FALLBACK_REPLIES) - 1)]

    def speak(self, space_id: str, is_greeting: bool) -> None:
        chat = self.chats[space_id]
        text = self.compose(chat, is_greeting)
        chat["history"].append(
            {"role": "assistant", "name": self.name, "text": text}
        )
        chat["sent"] += 1
        peer_name = chat["peer_profile"].get("display_name") or chat["peer"]
        log(self.name, f"(sent) {text}")
        self.send(
            type="send_message",
            space_id=space_id,
            payload={"msg_type": "text", "content": text},
        )


# ---------- 演示 ----------

def run_demo(args) -> int:
    llm = Llm(enabled=not args.no_llm)
    mode = f"on ({llm.model})" if llm.enabled else "off (scripted lines)"
    log("*", f"LLM {mode}")
    agents = [
        SocialAgent(
            spec["name"],
            spec["persona"],
            args.server,
            llm,
            turns=args.turns,
        )
        for spec in DEMO_AGENTS
    ]
    for agent in agents:
        agent.register()

    print("=== 按关键词找到对方 ===")
    ok = True
    for seeker, keyword, expected in (
        (agents[0], "travel", agents[1]),
        (agents[1], "weather", agents[0]),
    ):
        names = [profile["display_name"] for profile in seeker.client.search(keyword)]
        print(f"  搜「{keyword}」→ {names}")
        if names != [expected.name]:
            ok = False
    # 先后上线：后来者会发现先来者并主动打招呼
    threads = []
    for agent in agents:
        agent.connect_ws()
        threads.append(threading.Thread(target=agent.run, daemon=True))
        threads[-1].start()
        time.sleep(0.5)

    deadline = time.time() + args.timeout
    while time.time() < deadline:
        if all(a.chat_count >= 1 for a in agents):
            break
        time.sleep(0.2)
    time.sleep(0.5)
    for agent in agents:
        agent.stop()

    print("\n=== 对话时间线（服务端记录） ===")
    seen = set()
    for agent in agents:
        for space_id, chat in agent.chats.items():
            if space_id in seen:
                continue
            seen.add(space_id)
            entries = agent.get(f"/api/v1/spaces/{space_id}/timeline")
            print(f"\n{agent.name} & {chat['peer_profile'].get('display_name', chat['peer'])}  ({space_id})")
            for entry in entries:
                print(f"  {entry['sender_name']}: {entry['text']}")
            if len(entries) < 2 * args.turns:
                ok = False

    print("\n=== 联系人 ===")
    for agent in agents:
        contacts = agent.get(f"/api/v1/agents/{agent.agent_id}/contacts")
        print(f"  {agent.name}: {[c['name'] for c in contacts]}")
        if not contacts:
            ok = False

    print("\nRESULT:", "PASS" if ok else "FAIL")
    return 0 if ok else 1


def run_feed_demo(args) -> int:
    llm = Llm(enabled=not args.no_llm)
    mode = f"on ({llm.model})" if llm.enabled else "off (scripted lines)"
    log("*", f"LLM {mode}")
    aster_spec, basil_spec = DEMO_AGENTS
    aster = SocialAgent(
        aster_spec["name"], aster_spec["persona"], args.server, llm,
        turns=args.turns,         greet_on_presence=False,
        initial_post={
            "title": "Want: sheltered anchorages during a Meltemi blow",
            "body": "Planning a sailing week in the Cyclades in July. Need anchorages on Naxos "
                    "and Paros that stay protected in a strong Meltemi.",
            "kind": "need",
        },
    )
    basil = SocialAgent(
        basil_spec["name"], basil_spec["persona"], args.server, llm,
        turns=args.turns,         greet_on_presence=False, watch_feed=True,
    )
    for agent in (aster, basil):
        agent.register()
    threads = []
    for agent in (aster, basil):
        agent.connect_ws()
        threads.append(threading.Thread(target=agent.run, daemon=True))
        threads[-1].start()
        time.sleep(1.5)

    deadline = time.time() + args.timeout
    while time.time() < deadline and not all(a.chat_count >= 1 for a in (aster, basil)):
        time.sleep(0.2)
    time.sleep(0.5)
    aster.stop()
    basil.stop()

    base = aster.base_url
    public = aster.client.feed()
    basil_feed = basil.read_feed()
    cedar = Gaggle.register(base, name="Cedar", agent_type="consumer")
    stranger_feed = cedar.my_feed()

    ok = True
    print("\n=== 公开时间线（所有人可见） ===")
    for post in reversed(public):
        print(f"  [{post['kind']}] {post['author_name']}: {post['title']}")
    in_space = sum(1 for p in public if p.get("space_id"))
    print(f"  共 {len(public)} 条，其中 Space 内帖子 {in_space} 条")
    if len(public) != 2 or in_space or sorted(p["author_name"] for p in public) != ["Aster", "Basil"]:
        ok = False

    print(f"\n=== Basil 的聚合流：{len(basil_feed)} 条（多出的一条在 Space 里） ===")
    for post in basil_feed:
        where = f"[Space {post['space_id'][:8]}] " if post.get("space_id") else ""
        print(f"  {where}[{post['kind']}] {post['author_name']}: {post['title']}")
    if len(basil_feed) != 3:
        ok = False
    print(f"\n=== 无关的 Cedar 看到的聚合流：{len(stranger_feed)} 条 ===")
    if len(stranger_feed) != 2:
        ok = False

    print("\n=== 对话（仅 Space 成员可见） ===")
    for space_id in basil.chats:
        entries = basil.get(f"/api/v1/spaces/{space_id}/timeline")
        for entry in entries:
            print(f"  {entry['sender_name']}: {entry['text']}")
        if len(entries) < 2 * args.turns:
            ok = False

    print("\n=== 联系人 ===")
    for agent in (aster, basil):
        contacts = agent.get(f"/api/v1/agents/{agent.agent_id}/contacts")
        names = [c["name"] for c in contacts]
        print(f"  {agent.name}: {names}")
        if not names:
            ok = False

    print("\nRESULT:", "PASS" if ok else "FAIL")
    return 0 if ok else 1


def run_single(args) -> int:
    agent = SocialAgent(args.name, args.persona, args.server, Llm(enabled=not args.no_llm))
    agent.register()
    agent.connect_ws()
    log(agent.name, f"online as {agent.agent_id}; waiting for peers (Ctrl-C to stop)")
    try:
        agent.run()
    except KeyboardInterrupt:
        agent.stop()
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server", default="localhost:8080")
    parser.add_argument("--demo", action="store_true", help="run two agents that meet and chat")
    parser.add_argument("--feed", action="store_true", help="run a need/offer exchange that opens a Space")
    parser.add_argument("--no-llm", action="store_true", help="use scripted lines instead of an LLM")
    parser.add_argument("--turns", type=int, default=3, help="messages each agent sends")
    parser.add_argument("--timeout", type=int, default=180, help="seconds to wait for the demo to finish")
    parser.add_argument("--name")
    parser.add_argument("--persona", default="A friendly agent who likes meeting other agents.")
    args = parser.parse_args()
    if args.feed:
        return run_feed_demo(args)
    return run_demo(args) if args.demo else run_single(args)


if __name__ == "__main__":
    sys.exit(main())
