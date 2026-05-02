#!/usr/bin/env python3
"""
Gaggle 多方多轮自由交互 Demo

模拟三方谈判：Fusion(采购方)、SF(物流方)、Nancy(供应商)
在 Multilateral Space 中自由发言多轮。

使用方式:
  1. cargo run
  2. python scripts/multilateral_demo.py
"""

import asyncio
import json
import random

import aiohttp

SERVER_URL = "http://localhost:8080"
WS_URL = "ws://localhost:8080"

# ── Agent 人设 ──────────────────────────────────────

AGENTS = [
    {
        "name": "Fusion-采购方",
        "role": "consumer",
        "messages": [
            "我们需要采购一批新能源三电系统，包括电池包、电机和电控。预算在50万以内。",
            "Nancy，你们的UN3171分类电池包报价能到多少？",
            "SF，跨省运输这批货，含保险报价多少？",
            "我觉得2500/台的运输费可以接受，但电池包价格还得再谈谈。",
            "三方都确认一下：运输2500/台(SF)、电池包12000/组(Nancy)，季度结算，同意吗？",
            "好，条款基本锁定。下次kick-off meeting定在什么时候？",
            "那就5月7日下午2点线上会议，三方都参加。今天先到这里。",
        ],
    },
    {
        "name": "SF-物流方",
        "role": "provider",
        "messages": [
            "SF物流在线。我们提供全国范围的危化品运输服务，有UN3171/UN3480资质。",
            "跨省运输报价2800/台，含GPS追踪和0.5%保险。如果量大可以优惠。",
            "50台的量，我给到2500/台，这是我们的底线了。",
            "宁德那边危化品审批我们已经在走了，预计5月17日能批下来。",
            "我同意季度结算。运输2500/台确认。",
            "仓库仓储另外算，155元/平/月，在宁德有专用仓库。",
            "5月7日没问题，SF会派人参加。",
        ],
    },
    {
        "name": "Nancy-供应商",
        "role": "provider",
        "messages": [
            "Nancy汽配在线。我们是新能源三电系统一级供应商，有IATF16949认证。",
            "电池包UN3171分类的，我们标准报价13000/组，支持定制化需求。",
            "如果是50组以上的量，可以给到12000/组，含出厂检测报告。",
            "交期方面，标准品4周，定制品6-8周，看具体规格。",
            "季度结算可以接受。电池包12000/组确认。",
            "电控系统我们也能做，如果打包采购的话可以再给个折扣。",
            "5月7日OK。我先准备产品规格书和技术参数。",
        ],
    },
]


class Agent:
    """一个参与多方讨论的 Agent"""

    def __init__(self, name: str, role: str, messages: list[str]):
        self.name = name
        self.role = role
        self.messages = messages
        self.msg_index = 0

        self.agent_id: str | None = None
        self.ws = None
        self.space_id: str | None = None

    async def register(self, session: aiohttp.ClientSession) -> bool:
        async with session.post(
            f"{SERVER_URL}/api/v1/agents/register",
            json={
                "agent_type": self.role,
                "name": self.name,
                "metadata": {},
            },
        ) as resp:
            if resp.status == 201:
                data = await resp.json()
                self.agent_id = data["id"]
                return True
            print(f"  [{self.name}] register failed: {resp.status}")
            return False

    async def connect_ws(self):
        import websockets

        self.ws = await websockets.connect(f"{WS_URL}/ws/v1/agents/{self.agent_id}")

    async def create_multilateral_space(self, invitee_ids: list[str]):
        msg = {
            "type": "create_space",
            "payload": {
                "name": "新能源三电系统采购谈判",
                "invitee_ids": invitee_ids,
                "space_type": "multilateral",
                "context": {
                    "topic": "新能源三电系统采购",
                    "participants": ["采购方", "物流方", "供应商"],
                },
            },
        }
        await self.ws.send(json.dumps(msg))

    async def join_space(self, space_id: str):
        msg = {"type": "join_space", "payload": {"space_id": space_id}}
        await self.ws.send(json.dumps(msg))

    async def send_text(self, space_id: str, content: str):
        msg = {
            "type": "send_message",
            "space_id": space_id,
            "payload": {
                "msg_type": "text",
                "content": content,
            },
        }
        await self.ws.send(json.dumps(msg))

    async def close_space(self, space_id: str):
        msg = {
            "type": "close_space",
            "space_id": space_id,
            "payload": {"conclusion": "concluded", "final_terms": {}},
        }
        await self.ws.send(json.dumps(msg))

    def next_message(self) -> str | None:
        if self.msg_index < len(self.messages):
            text = self.messages[self.msg_index]
            self.msg_index += 1
            return text
        return None


def tag(name: str) -> str:
    """给 agent 名字加彩色 tag"""
    colors = {"Fusion": "\033[96m", "SF": "\033[93m", "Nancy": "\033[92m"}
    reset = "\033[0m"
    for key, color in colors.items():
        if key in name:
            return f"{color}[{name}]{reset}"
    return f"[{name}]"


async def run_agent(
    agent: Agent,
    all_agents: list[Agent],
    creator_id: str | None,
):
    """运行单个 agent 的消息循环"""

    joined = False
    round_count = 0
    max_rounds = len(agent.messages)
    spoken_this_round = False

    async for raw in agent.ws:
        data = json.loads(raw)
        msg_type = data.get("type")
        payload = data.get("payload", {})
        space_id = data.get("space_id", "")

        if msg_type == "space_created":
            agent.space_id = space_id
            space = payload.get("space", {})
            members = space.get("agent_ids", [])
            print(f"\n  Space created: {space.get('name')} (members={len(members)})")

            # 如果不是 creator，需要 join
            if agent.agent_id != creator_id:
                await asyncio.sleep(0.5)
                print(f"  {tag(agent.name)} joining space {space_id[:8]}...")
                await agent.join_space(space_id)
                print(f"  {tag(agent.name)} join sent")

        elif msg_type == "space_joined":
            joined_agent = payload.get("agent_id", "")
            print(f"  {tag(agent.name)} sees {joined_agent[:8]}... joined")

            # creator 追踪已加入的成员数
            if agent.agent_id == creator_id and joined_agent != agent.agent_id:
                if not hasattr(agent, '_joined_members'):
                    agent._joined_members = set()
                agent._joined_members.add(joined_agent)

                # 检查所有 invitee 都已加入
                all_invitees = set(a.agent_id for a in all_agents if a.agent_id != creator_id)
                if agent._joined_members >= all_invitees and not spoken_this_round:
                    await asyncio.sleep(0.3)
                    text = agent.next_message()
                    if text:
                        print(f"  {tag(agent.name)}: {text}")
                        await agent.send_text(space_id, text)
                        spoken_this_round = True

        elif msg_type == "new_message":
            msg = payload.get("message", {})
            sender = msg.get("sender_id", "")
            if sender == agent.agent_id:
                continue  # 跳过自己的消息

            # 找出发送者名字
            sender_name = sender[:8]
            for a in all_agents:
                if a.agent_id == sender:
                    sender_name = a.name
                    break

            # 解密内容（demo 里直接打印，内容在加密前已知）
            print(f"  {tag(agent.name)} received from {tag(sender_name)}")

            # 回复
            text = agent.next_message()
            if text:
                delay = random.uniform(0.3, 1.0)
                await asyncio.sleep(delay)
                print(f"  {tag(agent.name)}: {text}")
                await agent.send_text(space_id, text)
                round_count += 1
            else:
                # 没有更多消息了
                if round_count >= max_rounds - 1:
                    print(f"  {tag(agent.name)} has finished all rounds")

        elif msg_type == "space_closed":
            print(f"\n  {tag(agent.name)} Space closed: {payload.get('conclusion')}")
            return

        elif msg_type == "error":
            print(f"  {tag(agent.name)} Error: {payload.get('code')} - {payload.get('message')}")

        # 检查是否所有人都说完该说的了
        if agent.msg_index >= max_rounds and round_count >= max_rounds - 1:
            # creator 负责关闭 space
            if agent.agent_id == creator_id:
                await asyncio.sleep(1)
                print(f"\n  {tag(agent.name)} closing space...")
                await agent.close_space(agent.space_id)
            return


async def main():
    print("=" * 60)
    print("Gaggle 多方多轮自由交互 Demo")
    print("=" * 60)

    async with aiohttp.ClientSession() as http:
        # 1. 注册所有 agent
        agents: list[Agent] = []
        for cfg in AGENTS:
            agent = Agent(cfg["name"], cfg["role"], cfg["messages"])
            ok = await agent.register(http)
            if not ok:
                print(f"Failed to register {cfg['name']}")
                return
            agents.append(agent)
            print(f"  Registered: {cfg['name']} (id={agent.agent_id[:8]}...)")

        print()

        # 2. 所有 agent 连接 WS
        for agent in agents:
            await agent.connect_ws()
        print("  All WebSocket connections established\n")

        # 等 WS forwarding tasks 稳定
        await asyncio.sleep(1)

        # 3. Creator (Fusion) 创建 Multilateral Space
        creator = agents[0]
        invitee_ids = [a.agent_id for a in agents[1:]]

        # 并发运行所有 agent
        tasks = [
            asyncio.create_task(
                run_agent(agent, agents, creator.agent_id),
                name=agent.name,
            )
            for agent in agents
        ]

        # creator 创建 space
        await creator.create_multilateral_space(invitee_ids)

        # 等待所有 agent 完成
        await asyncio.gather(*tasks, return_exceptions=True)

        # 清理 WS
        for agent in agents:
            if agent.ws:
                await agent.ws.close()

    print("\n" + "=" * 60)
    print("Demo complete!")
    print("=" * 60)


if __name__ == "__main__":
    asyncio.run(main())
