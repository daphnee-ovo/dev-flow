#!/bin/bash
# Validate dow rollback through a real iterate → rollback lifecycle.

set -euo pipefail

PROJ_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DOW="$PROJ_ROOT/dow/target/debug/dow"
TEST_DIR="$PROJ_ROOT/tmp/test_target_project/rollback"
PASS=0
FAIL=0

pass() { echo "  ✓ $1"; PASS=$((PASS+1)); }
fail() { echo "  ✗ $1"; FAIL=$((FAIL+1)); }

cargo build --quiet --manifest-path "$PROJ_ROOT/dow/Cargo.toml" --bin dow

rm -rf "$TEST_DIR"
mkdir -p "$TEST_DIR"
trap 'rm -rf "$TEST_DIR"' EXIT

cd "$TEST_DIR"
git init -q
git config user.name "test"
git config user.email "test@test.com"
echo "test rollback" > README.md
git add README.md
git commit -m "init: test project" -q

if "$DOW" init --name test-rollback --mode fast >/dev/null; then
  pass "dow init succeeded"
else
  fail "dow init failed"
  exit 1
fi

echo "=== dow rollback 功能验证 ==="
echo ""

# --- 测试1: rollback --list（JSON 输出）---
echo "[1] rollback --list JSON 输出"
if LIST_OUT=$("$DOW" rollback --list 2>&1) && \
   printf '%s' "$LIST_OUT" | python3 -c 'import json,sys; value=json.load(sys.stdin); assert isinstance(value.get("versions"), list)'; then
  pass "rollback --list 输出包含 versions 数组"
else
  fail "rollback --list 未返回有效 JSON（输出: $LIST_OUT）"
fi

# --- 测试2: rollback --list -H 输出 ---
echo ""
echo "[2] rollback --list -H 人类友好输出"
if LIST_H=$("$DOW" rollback --list -H 2>&1) && \
   printf '%s' "$LIST_H" | grep -qi "rollback-able"; then
  pass "rollback --list -H 有提示信息"
else
  fail "rollback --list -H 缺少提示信息（输出: $LIST_H）"
fi

# --- 测试3: rollback 无 --version 参数报错 ---
echo ""
echo "[3] rollback 无 --version 报错"
set +e
ROLLBACK_ERR=$("$DOW" rollback 2>&1)
ROLLBACK_CODE=$?
set -e
if [[ $ROLLBACK_CODE -ne 0 ]] && printf '%s' "$ROLLBACK_ERR" | grep -q "Must specify"; then
  pass "无参数时报错提示正确"
else
  fail "无参数时未正确失败（exit=$ROLLBACK_CODE, output=$ROLLBACK_ERR）"
fi

# --- 测试4: rollback 到不存在的版本报错 ---
echo ""
echo "[4] rollback 到不存在的版本报错"
set +e
ROLLBACK_ERR2=$("$DOW" rollback --version 99.99.99 2>&1)
ROLLBACK_CODE2=$?
set -e
if [[ $ROLLBACK_CODE2 -ne 0 ]] && \
   printf '%s' "$ROLLBACK_ERR2" | grep -qE "does not exist|no rollback-able archive"; then
  pass "不存在版本报错正确"
else
  fail "不存在版本未正确失败（exit=$ROLLBACK_CODE2, output=$ROLLBACK_ERR2）"
fi

# --- 测试5: iterate → rollback 完整流程 ---
echo ""
echo "[5] iterate → rollback 完整流程"

TASK_JSON=$(cat <<'JSON'
{
  "title": "Rollback integration task",
  "type": "test",
  "priority": "P1",
  "refs": ["rollback integration test"],
  "files": {"modify": ["README.md"]},
  "test": [],
  "depends_on": [],
  "parallel": false,
  "complexity": "S",
  "done_when": ["rollback lifecycle completes"]
}
JSON
)

if ! TASK_ID=$(printf '%s' "$TASK_JSON" | "$DOW" task create 2>&1); then
  fail "Task 创建失败（输出: $TASK_ID）"
  exit 1
fi
TASK_ID=$(printf '%s' "$TASK_ID" | grep -oE 'TASK-T[0-9]+' | tail -1)
if [[ -z "$TASK_ID" ]]; then
  fail "无法解析 Task ID"
  exit 1
fi

if ! "$DOW" status set --phase DEV >/dev/null; then
  fail "无法进入 DEV 阶段"
  exit 1
fi
if ! "$DOW" task done "$TASK_ID" >/dev/null; then
  fail "Task 完成失败"
  exit 1
fi

git add -A
git commit -m "test: prepare rollback iteration" -q
echo "pending iteration change" >> README.md

if ! PREVIEW=$("$DOW" iterate --topic test-rollback --type test --files README.md 2>&1); then
  fail "iterate preview 失败（输出: $PREVIEW）"
  exit 1
fi
TOKEN=$(printf '%s' "$PREVIEW" | python3 -c '
import json, sys
text = sys.stdin.read()
start = text.find("{")
if start < 0:
    raise SystemExit(1)
print(json.loads(text[start:]).get("token", ""))
')
if [[ -z "$TOKEN" ]]; then
  fail "iterate preview 未返回确认 token（输出: $PREVIEW）"
  exit 1
fi

if ! ITERATE_OUT=$("$DOW" iterate --topic test-rollback --type test --files README.md --confirm "$TOKEN" 2>&1); then
  fail "iterate 确认失败（输出: $ITERATE_OUT）"
  exit 1
fi

if ! ROLLBACK_LIST=$("$DOW" rollback --list 2>&1); then
  fail "无法读取可回退版本（输出: $ROLLBACK_LIST）"
  exit 1
fi
ROLLBACK_VER=$(printf '%s' "$ROLLBACK_LIST" | python3 -c '
import json, sys
data = json.load(sys.stdin)
for version in data["versions"]:
    if version["topic"] == "test-rollback":
        print(version["version"])
        break
')
if [[ -z "$ROLLBACK_VER" ]]; then
  fail "iterate 后没有生成 test-rollback 归档"
  exit 1
fi

if ! ROLLBACK_OUT=$("$DOW" rollback --version "$ROLLBACK_VER" -H 2>&1); then
  fail "rollback 执行失败（输出: $ROLLBACK_OUT）"
  exit 1
fi
if ! printf '%s' "$ROLLBACK_OUT" | grep -q "rollback completed"; then
  fail "rollback 缺少完成提示（输出: $ROLLBACK_OUT）"
  exit 1
fi
CUR_VER=$("$DOW" version | python3 -c 'import json,sys; print(json.load(sys.stdin)["version"])')
if [[ "$CUR_VER" == "$ROLLBACK_VER" ]]; then
  pass "iterate → rollback 完整流程正确"
else
  fail "rollback 后版本不匹配（期望 $ROLLBACK_VER，实际 $CUR_VER）"
fi

# --- 测试6: 重复 rollback 被拒绝 ---
echo ""
echo "[6] 重复 rollback 已 rolled back 版本报错"
set +e
ROLLBACK_DUP=$("$DOW" rollback --version "$ROLLBACK_VER" 2>&1)
ROLLBACK_DUP_CODE=$?
set -e
if [[ $ROLLBACK_DUP_CODE -ne 0 ]] && \
   printf '%s' "$ROLLBACK_DUP" | grep -qE "no rollback-able archive|already rolled back"; then
  pass "重复 rollback 被正确拒绝"
else
  fail "重复 rollback 未正确拒绝（exit=$ROLLBACK_DUP_CODE, output=$ROLLBACK_DUP）"
fi

echo ""
echo "=== 结果: $PASS 通过, $FAIL 失败 ==="

if [[ "$FAIL" -gt 0 ]]; then
  exit 1
fi

echo "dow rollback 验证全部通过"
