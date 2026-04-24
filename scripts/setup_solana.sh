#!/bin/bash
# Gaggle Solana Devnet 环境设置脚本
#
# 使用方法：
#   ./scripts/setup_solana.sh          # 交互式：生成新 keypair
#   ./scripts/setup_solana.sh <base58> # 使用已有的 base58 私钥
#
# 生成的 keypair 自动保存到 .env 文件

set -e

GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

echo -e "${GREEN}=== Gaggle Solana Devnet Setup ===${NC}"

# 检查 solana CLI
if ! command -v solana &>/dev/null; then
    echo -e "${YELLOW}solana CLI 未安装，正在安装...${NC}"
    sh -c "$(curl -sSfL https://release.anza.xyz/stable/install)"
    export PATH="$HOME/.local/share/solana/install/active_release/bin:$PATH"
fi

# 生成或使用现有 keypair
if [ -n "$1" ]; then
    # 使用传入的 base58 私钥
    PRIVATE_KEY="$1"
    echo "使用传入的 base58 私钥"
else
    # 生成新的 keypair
    echo -e "${YELLOW}生成新的 Solana keypair...${NC}"
    TEMP_FILE=$(mktemp)
    solana-keygen new --no-bip39-passphrase --outfile "$TEMP_FILE" --force

    # 从 JSON 文件提取 base58 编码
    # solana-keygen 输出的是 [u8; 64] JSON 数组格式
    # 需要转换为 base58
    PRIVATE_KEY=$(python3 -c "
import json, base58
with open('$TEMP_FILE') as f:
    data = json.load(f)
print(base58.b58encode(bytes(data)).decode())
")

    rm -f "$TEMP_FILE"
    echo -e "${GREEN}新 keypair 已生成${NC}"
fi

# 获取公钥
PUBKEY=$(python3 -c "
import base58
keypair = base58.b58decode('$PRIVATE_KEY')
if len(keypair) != 64:
    print('ERROR: Invalid keypair length')
    exit(1)
from nacl.signing import SigningKey
# 前32字节是私钥
sk = SigningKey(keypair[:32])
vk = sk.verify_key
# 公钥是后32字节
pubkey = bytes(vk)
print(''.join(f'{b:02x}' for b in pubkey))
" 2>/dev/null || echo "unknown")

echo -e "${GREEN}Payer Pubkey: ${PUBKEY}${NC}"

# 写入 .env 文件
ENV_FILE=".env"
if [ -f "$ENV_FILE" ]; then
    # 更新已有的 SOLANA_PRIVATE_KEY
    if grep -q "SOLANA_PRIVATE_KEY" "$ENV_FILE"; then
        sed -i.bak "s|SOLANA_PRIVATE_KEY=.*|SOLANA_PRIVATE_KEY=${PRIVATE_KEY}|" "$ENV_FILE"
        rm -f "${ENV_FILE}.bak"
    else
        echo "SOLANA_PRIVATE_KEY=${PRIVATE_KEY}" >> "$ENV_FILE"
    fi
else
    echo "SOLANA_PRIVATE_KEY=${PRIVATE_KEY}" > "$ENV_FILE"
    echo "SOLANA_RPC_URL=https://api.devnet.solana.com" >> "$ENV_FILE"
fi

echo -e "${GREEN}.env 文件已更新${NC}"

# 请求 airdrop
echo -e "${YELLOW}请求 devnet SOL airdrop...${NC}"

# 用 solana CLI 临时设置 keypair 来 airdrop
TEMP_KEYFILE=$(mktemp)
echo "$PRIVATE_KEY" | python3 -c "
import sys, json, base58
b58 = sys.stdin.read().strip()
keypair_bytes = base58.b58decode(b58)
print(json.dumps(list(keypair_bytes)))
" > "$TEMP_KEYFILE"

solana airdrop 2 "$(solana-keygen pubkey "$TEMP_KEYFILE")" --url devnet || echo -e "${YELLOW}Airdrop 可能需要手动重试${NC}"
rm -f "$TEMP_KEYFILE"

echo ""
echo -e "${GREEN}=== 设置完成 ===${NC}"
echo "运行以下命令启动 Gaggle："
echo "  source .env && export SOLANA_PRIVATE_KEY && cargo run"
echo ""
echo "Solana Explorer 查看 payer："
echo "  https://explorer.solana.com/address/${PUBKEY}?cluster=devnet"
