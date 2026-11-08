# Issue 定义规范

Issue 描述一个需要修复的问题。通过 `dow issue create` 创建、`dow issue show` 查看、`dow issue close` 关闭，状态以 `dow issue list` 的展示为准。

## 字段说明

| 字段 | 值 | 说明 |
|------|-----|------|
| title | 文本 | 问题标题 |
| type | `test` / `other` / `audit` | **必填**。问题来源：test 由 dow test 发现，audit 由审计发现，other 为手动创建 |
| severity | `P0` / `P1` / `P2` | **必填**。P0=阻塞、P1=严重、P2=轻微 |
| location | 文件路径:行号 | 问题所在位置 |
| description | 文本 | 具体描述 |
| reproduce | 文本（可选） | 复现步骤 |
| files | 对象 | 关联文件，含 `create` / `modify` 两个字符串数组；至少一个包含非空路径 |
| fix | 文本 | 关闭前填写的修复说明 |

## 使用规则

- 创建：`dow issue create`，必填 `title`、`type`、`severity`、`location`、`description`、`files`
- 修复后先用 `dow issue update <ID> --fix "..."` 记录修复说明，再执行 `dow issue close <ID>` 关闭
- 未关闭的 P0 issue 会阻止 `/iterate`；P1/P2 可以携带到下一轮

## 优先级说明

- **P0**：阻塞性问题，必须最先处理
- **P1**：重要但不阻塞其他工作
- **P2**：轻微问题，有余力时处理
