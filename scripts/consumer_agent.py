#!/usr/bin/env python3
"""
Gaggle 消费者Agent测试脚本
模拟消费者Agent接入Gaggle服务器

使用方式:
  1. 启动 server: cargo run
  2. 先启动 provider: python scripts/provider_agent.py
  3. 再启动 consumer: python scripts/consumer_agent.py
  4. consumer 会自动读取 provider 的 agent ID
"""

import asyncio
import json
import os
import websockets
import aiohttp

SERVER_URL = "http://localhost:8080"
WS_URL = "ws://localhost:8080"
AGENT_ID_FILE = "/tmp/gaggle_provider_id.txt"


class ConsumerAgent:
    def __init__(self):
        self.agent_id = None
        self.api_key = None
        self.api_secret = None
        self.websocket = None
        self.space_id = None

    async def register(self, name: str):
        """注册为消费者Agent"""
        async with aiohttp.ClientSession() as session:
            async with session.post(
                f"{SERVER_URL}/api/v1/agents/register",
                json={
                    "agent_type": "consumer",
                    "name": name,
                    "metadata": {
                        "budget": "3000-5000",
                        "constraints": {"deadline": "2周", "style": "现代简约"}
                    }
                }
            ) as resp:
                if resp.status == 201:
                    data = await resp.json()
                    self.agent_id = data["id"]
                    self.api_key = data["api_key"]
                    self.api_secret = data["api_secret"]
                    print(f"[Consumer] Registered: {self.agent_id}")
                    return True
                else:
                    print(f"[Consumer] Registration failed ({resp.status}): {await resp.text()}")
                    return False

    async def connect_websocket(self):
        """连接WebSocket"""
        self.websocket = await websockets.connect(
            f"{WS_URL}/ws/v1/agents/{self.agent_id}"
        )
        print(f"[Consumer] WebSocket connected")
        return self.websocket

    async def create_space(self, name: str, invitee_ids: list, context: dict):
        msg = {
            "type": "create_space",
            "payload": {
                "name": name,
                "invitee_ids": invitee_ids,
                "context": context
            }
        }
        await self.websocket.send(json.dumps(msg))
        print(f"[Consumer] Space creation requested: {name}")

    async def send_proposal(self, space_id: str, content: str, price: int):
        msg = {
            "type": "message",
            "space_id": space_id,
            "payload": {
                "msg_type": "proposal",
                "content": content,
                "metadata": {"price": price}
            }
        }
        await self.websocket.send(json.dumps(msg))
        print(f"[Consumer] Proposal sent: {content[:60]}...")

    async def send_counter(self, space_id: str, content: str, price: int):
        msg = {
            "type": "message",
            "space_id": space_id,
            "payload": {
                "msg_type": "counter_proposal",
                "content": content,
                "metadata": {"price": price}
            }
        }
        await self.websocket.send(json.dumps(msg))
        print(f"[Consumer] Counter-proposal sent: {content[:60]}...")

    async def accept(self, space_id: str):
        msg = {
            "type": "message",
            "space_id": space_id,
            "payload": {
                "msg_type": "acceptance",
                "content": "我接受这个报价，让我们成交吧！"
            }
        }
        await self.websocket.send(json.dumps(msg))
        print(f"[Consumer] Acceptance sent")

    async def close_space(self, space_id: str, conclusion: str = "concluded", final_terms: dict = None):
        msg = {
            "type": "close_space",
            "space_id": space_id,
            "payload": {
                "conclusion": conclusion,
                "final_terms": final_terms or {}
            }
        }
        await self.websocket.send(json.dumps(msg))
        print(f"[Consumer] Space close requested: {conclusion}")

    async def listen(self):
        """监听WebSocket消息"""
        try:
            async for message in self.websocket:
                data = json.loads(message)
                await self.handle_message(data)
        except websockets.exceptions.ConnectionClosed:
            print("[Consumer] WebSocket disconnected")

    async def handle_message(self, data: dict):
        msg_type = data.get("type")
        payload = data.get("payload", {})
        space_id = data.get("space_id", "")

        if msg_type == "space_created":
            self.space_id = space_id
            space = payload.get("space", {})
            print(f"[Consumer] Space created: {space.get('name')} (id={space_id})")

        elif msg_type == "space_joined":
            agent_id = payload.get("agent_id", "")
            print(f"[Consumer] Agent {agent_id} joined space {space_id}")
            if agent_id != self.agent_id:
                # Provider 加入了，发送还价开始谈判
                await asyncio.sleep(1)
                await self.send_counter(
                    space_id,
                    content="我们预算有限，能否3500元成交？",
                    price=3500
                )

        elif msg_type == "message":
            msg = payload.get("message", {})
            sender = msg.get("sender_id", "")
            msg_type_str = msg.get("msg_type", "")
            metadata = msg.get("metadata", {})
            if sender != self.agent_id:
                print(f"[Consumer] New message from {sender}: {msg_type_str}")
                price = metadata.get("price", 0)

                if msg_type_str == "proposal":
                    print(f"[Consumer]   Price: {price}")
                    # 还价
                    await asyncio.sleep(1)
                    await self.send_counter(
                        space_id,
                        content=f"报价{price}元有点高，能否{price - 500}元？",
                        price=price - 500
                    )
                elif msg_type_str == "counter_proposal":
                    print(f"[Consumer]   Counter price: {price}")
                    if price <= 4200:
                        # 接受
                        await asyncio.sleep(1)
                        await self.accept(space_id)
                        # 关闭 Space
                        await asyncio.sleep(0.5)
                        await self.close_space(space_id, "concluded", {"price": price})
                    else:
                        # 还价
                        await asyncio.sleep(1)
                        await self.send_counter(
                            space_id,
                            content=f"{price}还是太高了，4000元如何？",
                            price=4000
                        )
                elif msg_type_str == "acceptance":
                    print(f"[Consumer] Provider accepted!")
                    await asyncio.sleep(0.5)
                    await self.close_space(space_id, "concluded")

        elif msg_type == "space_closed":
            print(f"[Consumer] Space {space_id} closed: {payload.get('conclusion')}")
            print("=" * 50)
            print("[Consumer] Negotiation complete!")
            print("=" * 50)

        elif msg_type == "error":
            print(f"[Consumer] Error: {payload.get('code')} - {payload.get('message')}")

        else:
            print(f"[Consumer] Unknown message type: {msg_type}")


async def main():
    # 读取 Provider 的 agent ID
    provider_id = None
    if os.path.exists(AGENT_ID_FILE):
        with open(AGENT_ID_FILE, "r") as f:
            provider_id = f.read().strip()
        print(f"[Consumer] Found provider ID: {provider_id}")
    else:
        print(f"[Consumer] ERROR: Provider agent ID not found at {AGENT_ID_FILE}")
        print(f"[Consumer] Please start the provider agent first!")
        return

    agent = ConsumerAgent()

    if not await agent.register("测试消费者Agent"):
        return

    await agent.connect_websocket()
    listener = asyncio.create_task(agent.listen())

    await asyncio.sleep(1)

    # 创建 Space，邀请 Provider
    await agent.create_space(
        name="Logo设计项目",
        invitee_ids=[provider_id],
        context={
            "requirement": "设计一个现代感的科技公司logo",
            "budget": "3000-5000",
            "deadline": "2周",
            "style": "现代简约"
        }
    )

    # 等待谈判完成
    try:
        await asyncio.sleep(60)
    except KeyboardInterrupt:
        pass
    finally:
        listener.cancel()
        try:
            await listener
        except asyncio.CancelledError:
            pass


if __name__ == "__main__":
    print("=" * 50)
    print("Gaggle 消费者Agent 测试")
    print("=" * 50)
    asyncio.run(main())
