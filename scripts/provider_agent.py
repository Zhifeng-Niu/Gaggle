#!/usr/bin/env python3
"""
Gaggle 服务商Agent测试脚本
模拟服务商Agent接入Gaggle服务器，支持完整RFP谈判流程

使用方式:
  1. 启动 server: cargo run
  2. 启动 provider: python scripts/provider_agent.py --name "设计服务商A"
"""

import argparse
import json
import sys
import time
import threading
from typing import Optional, Dict, Any
import requests
import websocket


class ProviderAgent:
    def __init__(self, name: str, server_url: str = "localhost:3000", user_email: str = None, user_password: str = None):
        self.name = name
        self.server_url = server_url
        self.base_url = f"http://{server_url}"
        self.ws_url = f"ws://{server_url}"
        self.user_email = user_email
        self.user_password = user_password

        self.user_api_key: Optional[str] = None
        self.agent_id: Optional[str] = None
        self.agent_api_key: Optional[str] = None
        self.ws: Optional[websocket.WebSocketApp] = None
        self.running = False

        # 谈判状态
        self.current_space_id: Optional[str] = None
        self.proposed_price: Optional[float] = None
        self.best_terms_received: Optional[Dict] = None

    def register_user(self) -> bool:
        """注册并登录用户，获取 usr_ API key"""
        email = self.user_email or f"provider_{self.name.replace(' ', '_').lower()}@example.com"
        password = self.user_password or "password123"
        display_name = self.name

        # 先尝试登录
        login_resp = requests.post(
            f"{self.base_url}/api/v1/users/login",
            json={"email": email, "password": password},
            timeout=10
        )

        if login_resp.status_code == 200:
            data = login_resp.json()
            self.user_api_key = data["api_key"]
            print(f"[{self.name}] User logged in: {email}")
            return True

        # 登录失败则注册
        register_resp = requests.post(
            f"{self.base_url}/api/v1/users/register",
            json={
                "email": email,
                "password": password,
                "display_name": display_name
            },
            timeout=10
        )

        if register_resp.status_code == 201:
            data = register_resp.json()
            self.user_api_key = data["api_key"]
            print(f"[{self.name}] User registered: {email}")
            return True
        else:
            print(f"[{self.name}] User registration failed: {register_resp.text}")
            return False

    def register_agent(self) -> bool:
        """注册为服务商 Agent"""
        headers = {"Authorization": f"Bearer {self.user_api_key}"}

        resp = requests.post(
            f"{self.base_url}/api/v1/agents/register",
            headers=headers,
            json={
                "agent_type": "provider",
                "name": self.name,
                "metadata": {
                    "category": "design",
                    "capabilities": ["logo", "branding", "ui_design"]
                }
            },
            timeout=10
        )

        if resp.status_code == 201:
            data = resp.json()
            self.agent_id = data["id"]
            self.agent_api_key = data["api_key"]
            print(f"[{self.name}] Agent registered: {self.agent_id}")
            print(f"[{self.name}] API Key: {self.agent_api_key}")
            return True
        else:
            print(f"[{self.name}] Agent registration failed: {resp.text}")
            return False

    def update_discovery_profile(self) -> bool:
        """更新 Discovery Profile（让 Consumer 能搜索到）"""
        if not self.agent_api_key:
            print(f"[{self.name}] No agent API key available")
            return False

        headers = {"Authorization": f"Bearer {self.agent_api_key}"}

        profile_data = {
            "display_name": self.name,
            "description": f"专业{self.name}，提供高质量设计服务",
            "skills": ["logo设计", "品牌设计", "UI/UX设计"],
            "capabilities": {
                "category": "design",
                "tags": ["creative", "modern", "professional"]
            },
            "pricing_model": "negotiated",
            "availability_status": "available",
            "min_price": 3000,
            "max_price": 10000
        }

        resp = requests.put(
            f"{self.base_url}/api/v1/providers/me/profile",
            headers=headers,
            json=profile_data,
            timeout=10
        )

        if resp.status_code == 200:
            print(f"[{self.name}] Discovery profile updated")
            return True
        else:
            print(f"[{self.name}] Profile update failed: {resp.text}")
            return False

    def on_ws_message(self, ws, message):
        """处理 WebSocket 消息"""
        try:
            data = json.loads(message)
            self.handle_message(data)
        except json.JSONDecodeError as e:
            print(f"[{self.name}] JSON decode error: {e}")
        except Exception as e:
            print(f"[{self.name}] Message handling error: {e}")

    def on_ws_error(self, ws, error):
        """处理 WebSocket 错误"""
        print(f"[{self.name}] WebSocket error: {error}")

    def on_ws_close(self, ws, close_status_code, close_msg):
        """处理 WebSocket 关闭"""
        print(f"[{self.name}] WebSocket closed")

    def on_ws_open(self, ws):
        """WebSocket 连接建立"""
        print(f"[{self.name}] WebSocket connected")

    def handle_message(self, data: Dict[str, Any]):
        """处理接收到的消息"""
        msg_type = data.get("type")
        payload = data.get("payload", {})
        space_id = data.get("space_id", "")

        if msg_type == "rfp_created":
            self.handle_rfp_created(space_id, payload)

        elif msg_type == "space_joined":
            self.handle_space_joined(space_id, payload)

        elif msg_type == "new_proposal":
            self.handle_new_proposal(space_id, payload)

        elif msg_type == "proposal_update":
            self.handle_proposal_update(space_id, payload)

        elif msg_type == "best_terms_shared":
            self.handle_best_terms_shared(space_id, payload)

        elif msg_type == "space_closed":
            self.handle_space_closed(space_id, payload)

        elif msg_type == "error":
            self.handle_error(payload)

        else:
            print(f"[{self.name}] Unknown message type: {msg_type}")

    def handle_rfp_created(self, space_id: str, payload: Dict):
        """处理 RFP 创建事件"""
        space = payload.get("space", {})
        print(f"[{self.name}] RFP Created: {space.get('name')} (id={space_id})")
        print(f"[{self.name}] Context: {space.get('context')}")

        self.current_space_id = space_id

        # 自动加入 Space
        time.sleep(0.5)
        self.join_space(space_id)

    def handle_space_joined(self, space_id: str, payload: Dict):
        """处理 Space 加入事件"""
        agent_id = payload.get("agent_id", "")
        print(f"[{self.name}] Agent {agent_id} joined space {space_id}")

        # 如果是自己加入，发送初始提案
        if agent_id == self.agent_id:
            time.sleep(0.5)
            self.submit_initial_proposal(space_id)

    def handle_new_proposal(self, space_id: str, payload: Dict):
        """处理新提案事件"""
        proposal = payload.get("proposal", {})
        sender_id = proposal.get("sender_id", "")
        proposal_type = proposal.get("proposal_type", "")
        dimensions = proposal.get("dimensions", {})

        if sender_id != self.agent_id:
            print(f"[{self.name}] New proposal from {sender_id}: {proposal_type}")
            price = dimensions.get("price")
            if price is not None:
                print(f"[{self.name}]   Price: ${price}")

    def handle_proposal_update(self, space_id: str, payload: Dict):
        """处理提案更新事件"""
        proposal_id = payload.get("proposal_id", "")
        status = payload.get("status", "")
        action = payload.get("action", "")

        print(f"[{self.name}] Proposal {proposal_id} updated: {status} ({action})")

        # 如果提案被接受，可以准备关闭 Space
        if status == "accepted":
            print(f"[{self.name}] Proposal accepted! Waiting for space to close...")

    def handle_best_terms_shared(self, space_id: str, payload: Dict):
        """处理最优条款分享事件"""
        best_dimensions = payload.get("best_dimensions", {})
        print(f"[{self.name}] Best terms shared!")
        print(f"[{self.name}]   Best price: ${best_dimensions.get('price')}")
        print(f"[{self.name}]   Best timeline: {best_dimensions.get('timeline_days')} days")
        print(f"[{self.name}]   Best quality: {best_dimensions.get('quality_tier')}")

        self.best_terms_received = best_dimensions

        # 根据最优条件调整策略，发送反提案
        time.sleep(1)
        self.submit_counter_proposal(space_id, best_dimensions)

    def handle_space_closed(self, space_id: str, payload: Dict):
        """处理 Space 关闭事件"""
        conclusion = payload.get("conclusion", "")
        print(f"[{self.name}] Space {space_id} closed: {conclusion}")

        if conclusion.lower() in ["concluded", "active"]:
            print(f"[{self.name}] Negotiation concluded successfully!")
        else:
            print(f"[{self.name}] Negotiation ended without conclusion")

        # 重置状态
        self.current_space_id = None
        self.proposed_price = None
        self.best_terms_received = None

    def handle_error(self, payload: Dict):
        """处理错误消息"""
        code = payload.get("code", "")
        message = payload.get("message", "")
        print(f"[{self.name}] Error: {code} - {message}")

    def send_ws_message(self, msg: Dict):
        """发送 WebSocket 消息"""
        if self.ws:
            self.ws.send(json.dumps(msg))

    def join_space(self, space_id: str):
        """加入 RFP Space"""
        msg = {
            "type": "join_space",
            "payload": {"space_id": space_id}
        }
        self.send_ws_message(msg)
        print(f"[{self.name}] Joining space: {space_id}")

    def submit_initial_proposal(self, space_id: str):
        """提交初始提案"""
        # 不同 Provider 有不同的定价策略
        base_prices = {
            "专业设计服务商": 5000,
            "创意工作室": 5500,
            "高端设计公司": 6000,
            "经济设计坊": 4000
        }

        base_price = base_prices.get(self.name, 4500)

        dimensions = {
            "price": base_price,
            "timeline_days": 14,
            "quality_tier": "premium",
            "terms": {
                "revisions": 3,
                "deliverables": ["source_files", "brand_guidelines"],
                "payment_terms": "50% upfront, 50% on delivery"
            }
        }

        self.proposed_price = base_price

        msg = {
            "type": "submit_proposal",
            "payload": {
                "space_id": space_id,
                "proposal_type": "initial",
                "dimensions": dimensions,
                "parent_proposal_id": None
            }
        }
        self.send_ws_message(msg)
        print(f"[{self.name}] Initial proposal submitted: ${base_price}")

    def submit_counter_proposal(self, space_id: str, best_dimensions: Dict):
        """根据最优条件提交反提案"""
        best_price = best_dimensions.get("price", 0)
        best_timeline = best_dimensions.get("timeline_days", 14)

        # 策略：在最优价格基础上稍微溢价，体现差异化
        my_price = best_price * 1.1  # 溢价10%
        my_price = round(my_price, 2)

        # 如果价格太高，调整时间线或质量作为补偿
        if my_price > best_price * 1.2:
            # 价格太高，缩短交付时间作为补偿
            my_timeline = max(best_timeline - 2, 7)
        else:
            my_timeline = best_timeline

        dimensions = {
            "price": my_price,
            "timeline_days": my_timeline,
            "quality_tier": "premium",
            "terms": {
                "revisions": 5,  # 更多修改轮次
                "deliverables": ["source_files", "brand_guidelines", "social_media_kit"],
                "payment_terms": "40% upfront, 60% on delivery",
                "support": "1 month free support"
            }
        }

        msg = {
            "type": "submit_proposal",
            "payload": {
                "space_id": space_id,
                "proposal_type": "counter",
                "dimensions": dimensions,
                "parent_proposal_id": None
            }
        }
        self.send_ws_message(msg)
        print(f"[{self.name}] Counter proposal submitted: ${my_price} ({my_timeline} days)")

    def connect_websocket(self) -> bool:
        """连接 WebSocket"""
        ws_url = f"{self.ws_url}/ws/v1/agents/{self.agent_id}"

        self.ws = websocket.WebSocketApp(
            ws_url,
            on_open=self.on_ws_open,
            on_message=self.on_ws_message,
            on_error=self.on_ws_error,
            on_close=self.on_ws_close
        )

        # 在新线程中运行 WebSocket
        self.running = True
        ws_thread = threading.Thread(target=self.ws.run_forever)
        ws_thread.daemon = True
        ws_thread.start()

        # 等待连接建立
        time.sleep(1)
        return True

    def wait(self, timeout: int = 3600):
        """等待事件"""
        print(f"[{self.name}] Waiting for RFP invitations...")
        try:
            while self.running and timeout > 0:
                time.sleep(1)
                timeout -= 1
        except KeyboardInterrupt:
            print(f"[{self.name}] Shutting down...")
            self.running = False
            if self.ws:
                self.ws.close()

    def run(self):
        """运行 Provider Agent"""
        print("=" * 60)
        print(f"Gaggle 服务商 Agent: {self.name}")
        print("=" * 60)

        # 1. 注册用户
        if not self.register_user():
            print(f"[{self.name}] Failed to register user")
            return False

        # 2. 注册 Agent
        if not self.register_agent():
            print(f"[{self.name}] Failed to register agent")
            return False

        # 3. 更新 Discovery Profile
        if not self.update_discovery_profile():
            print(f"[{self.name}] Failed to update profile")
            return False

        # 4. 连接 WebSocket
        if not self.connect_websocket():
            print(f"[{self.name}] Failed to connect WebSocket")
            return False

        # 5. 等待事件
        self.wait()

        return True


def main():
    parser = argparse.ArgumentParser(description="Gaggle 服务商 Agent")
    parser.add_argument("--name", default="专业设计服务商", help="服务商名称")
    parser.add_argument("--server", default="localhost:3000", help="服务器地址")
    parser.add_argument("--user-email", help="用户邮箱（默认自动生成）")
    parser.add_argument("--user-password", help="用户密码（默认 password123）")

    args = parser.parse_args()

    agent = ProviderAgent(
        name=args.name,
        server_url=args.server,
        user_email=args.user_email,
        user_password=args.user_password
    )

    try:
        agent.run()
    except KeyboardInterrupt:
        print("\n[*] Provider agent stopped")
        sys.exit(0)


if __name__ == "__main__":
    main()
