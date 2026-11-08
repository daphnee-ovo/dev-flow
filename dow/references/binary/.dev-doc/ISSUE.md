# Issue 文件格式规范

## 路径

`dev-doc/<branch>/issue/issue_<YYYY-MM-DD>.md`

关闭状态只由条目的 checkbox 表达，文件名不随状态变化。

## Public Input

Issue create/update accepts a nested `files` object. CLI input uses
`--file '{"modify":["src/main.rs"]}'`; stdin JSON places it under the
top-level `files` key. `create` and `modify` are individually optional, but
at least one must contain a non-empty path. The Markdown representation below
intentionally keeps its existing `files_modify`/`files_create` field names.

## 模板

```markdown
---
nums: <issue 总数>
---

- [ ] ISSUE-I001：<标题>
  - type: test | other | audit
  - severity: P0
  - location：<文件路径:行号>
  - description：<具体描述>
  - reproduce：<复现方法，可选>
  - files_modify: [<修改文件，可选>]
  - files_create: [<创建文件，可选>]
  - fix：<关闭时填写修复说明>
- [x] ISSUE-I002：<标题>
  - type: other
  - severity: P1
  - location：<文件路径:行号>
  - description：<描述>
  - fix：修改了缓存失效逻辑
```

## 字段说明

| 字段 | 值 | 说明 |
|------|-----|------|
| type | `test` / `other` / `audit` | **必填**。每个 issue 的发现类型；`test` 表示 `dow test` 发现，`other` 表示手动创建，`audit` 表示审计发现 |
| nums | 数字 | 该文件中 issue 总数 |
| severity | `P0` / `P1` / `P2` | **必填**。P0=阻塞、P1=严重、P2=轻微 |
| location | 文件路径:行号 | 问题所在位置 |
| description | 文本 | 具体描述 |
| reproduce | 文本（可选） | 复现步骤 |
| files_modify | 字符串数组（可选） | 关联的修改文件 |
| files_create | 字符串数组（可选） | 关联的新增文件 |
| fix | 文本 | 关闭时填写修复说明 |

## 状态标记

- `- [ ]`：未关闭
- `- [x]`：已关闭（checkbox 勾选 = 问题已修复并验证）

## 完成规则

- 修复 issue 后将 `[ ]` 改为 `[x]` 并填写 fix 字段（`dow issue close` 或手动编辑），文件名保持不变
- `/iterate` 时归档已关闭条目到 `dev-doc/archive.db`（SQLite）；文件中没有未关闭条目时删除文件
- 未关闭的 issue 条目留在原文件带入下一轮迭代
- `/iterate` 前不允许存在未关闭的 P0 issue

## 优先级展示

dow hooks context 按优先级分层：P0 全关闭才展示 P1 标题。

## 命名规则

- 每个分支每天一个文件：`issue_<YYYY-MM-DD>.md`
- 创建新 issue：`dow issue create`（同一天追加到当天文件；格式可用 `dow issue schema` 查询）
