#!/bin/bash
# T13 验证脚本：检查 skills 和项目级文档是否正确包含 /issue 命令及目录结构更新

set -euo pipefail

PROJ_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }

echo "=== T13: 验证 skills 和项目级文档 ==="
echo ""

# --- 检查1: guides.md 含 /issue ---
echo "[1] guides.md 含 /issue"

GUIDES="$PROJ_ROOT/dow/references/docs/guides.md"
if [ ! -f "$GUIDES" ]; then
  fail "$GUIDES 文件不存在"
else
  if grep -q "/issue" "$GUIDES"; then
    pass "guides.md 含 /issue"
  else
    fail "guides.md 不含 /issue"
  fi
fi

# --- 检查2: inject_prompt/dev_flow.md 含 dow task ---
echo ""
echo "[2] inject_prompt/dev_flow.md 含 dow task"

INJECT="$PROJ_ROOT/dow/references/binary/inject_prompt/dev_flow.md"
if [ ! -f "$INJECT" ]; then
  fail "$INJECT 文件不存在"
elif grep -q 'dow task' "$INJECT"; then
  pass "inject_prompt 含 dow task"
else
  fail "inject_prompt 不含 dow task"
fi

# --- 检查3: inject_prompt 含 USER GUIDES 路径占位符 ---
echo ""
echo "[3] inject_prompt 含 USER GUIDES 路径占位符"

if [ ! -f "$INJECT" ]; then
  fail "$INJECT 文件不存在"
elif grep -q '{WORKFLOW_GUIDE_PATH}' "$INJECT" && grep -q 'USER GUIDES' "$INJECT"; then
  pass "inject_prompt 含 USER GUIDES 与路径占位符"
else
  fail "inject_prompt 缺少 USER GUIDES 或 {WORKFLOW_GUIDE_PATH}"
fi

# --- 检查4: dow/docs/dev-flow-spec.md 含 task/ 目录 ---
echo ""
echo "[4] dow/docs/dev-flow-spec.md 含 task/ 目录"

SPEC="$PROJ_ROOT/dow/docs/dev-flow-spec.md"
if [ ! -f "$SPEC" ]; then
  fail "$SPEC 文件不存在"
else
  if grep -q "task/" "$SPEC"; then
    pass "dev-flow-spec.md 含 task/ 目录"
  else
    fail "dev-flow-spec.md 不含 task/ 目录"
  fi
fi

# --- 检查5: dow/docs/dev-flow-spec.md archive 使用 SQLite archive.db ---
echo ""
echo "[5] dow/docs/dev-flow-spec.md archive 使用 archive.db"

if [ -f "$SPEC" ]; then
  if grep -q ".dev-doc/archive.db" "$SPEC" && grep -q "dow archive list/show/tasks/issues/doc/stats" "$SPEC"; then
    pass "dev-flow-spec.md archive 使用 SQLite archive.db"
  else
    fail "dev-flow-spec.md archive 格式不正确（期望 .dev-doc/archive.db 和 dow archive 查询）"
  fi
fi

# --- 检查6: Claude plugin manifest 包含 /issue 命令 ---
echo ""
echo "[6] Claude plugin manifest 含 /issue"

if python3 - "$PROJ_ROOT/targets/claude/plugin.json" <<'PY'
import json, sys
with open(sys.argv[1]) as f:
    data = json.load(f)
commands = set(data.get("commands", []))
sys.exit(0 if "./commands/issue.md" in commands else 1)
PY
then
  pass "targets/claude/plugin.json 含 /issue"
else
  fail "targets/claude/plugin.json 不含 /issue"
fi

# --- 汇总 ---
echo ""
echo "=== 结果: $PASS 通过, $FAIL 失败 ==="

if [ "$FAIL" -gt 0 ]; then
  exit 1
else
  echo "T13 验证全部通过"
  exit 0
fi
