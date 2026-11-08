# Task 定义规范

Task 是开发工作的工作单元。通过 `dow task create` 创建、`dow task list` 查看、`dow task done` 完成。

## Field Description

| 字段 | 说明 |
|------|------|
| title | 任务名称（祈使句） |
| type | 任务类型（见下方 Type 定义） |
| priority | `P0` / `P1` / `P2`：P0=阻塞后续任务，P1=重要但不阻塞，P2=可选优化 |
| refs | 关联的 SPEC 验收条件或需求来源 |
| files | 文件范围对象，含 `create` / `modify` 两个字符串数组；至少一个包含非空路径 |
| test | 测试文件路径或 shell 命令列表（可选） |
| depends_on | 前置依赖的任务 ID |
| parallel | 是否可与同级任务并行执行 |
| complexity | `S` / `M` / `L`（见下方 Complexity 定义） |
| done_when | **必填**。可验证的完成标准列表，必须客观具体 |

## Type 定义

| 值 | 含义 |
|------|------|
| `feat` | 新特性 |
| `fix` | 修复缺陷 |
| `refactor` | 代码重构 |
| `docs` | 文档修改 |
| `perf` | 优化代码，提高性能 |
| `test` | 测试用例修改 |
| `style` | 代码格式修改 |

## Priority 定义

- **P0**：阻塞后续任务或项目核心功能，必须最先完成
- **P1**：重要但不阻塞其他任务，P0 全部完成后执行
- **P2**：可选优化，所有 P0/P1 完成后有余力再做

判断标准：如果这个任务不做，其他任务能否继续？能 → P1/P2；不能 → P0。

## Complexity 定义

| 值 | 含义 | 判断标准 | 推荐工作模型 |
|------|------|----------|-------------|
| `S` | 小任务 | 影响 <=2 文件，有明确模板/规范可循 | 简单模型 |
| `M` | 中等任务 | 影响 3-5 文件或需要理解模块交互 | 正常或高级模型 |
| `L` | 大任务 | 涉及架构调整或 SPEC 中未明确的权衡，必须拆分或说明原因 | 高级模型 |

## done_when 规范

每项为一个独立的验收标准，优先使用可执行格式：`command | expected_output` 或 `command → exit_code`。

优秀（可自动验证）：
- "`bash tests/test_auth.sh` 全部 PASS"
- "`curl -s /api/users | jq length` 输出大于 0"
- "`source calc.sh && divide 1 0 2>&1` 输出包含 error 且退出码非 0"

合格（可人工验证）：
- "运行 `npm test` 全部通过"
- "访问 /login 能看到表单，错误密码显示红色提示"

不合格（模糊、不可验证）：
- "完成"、"实现了"、"代码写好了"、"输出错误信息"

## 使用规则

- 创建：`dow task create`，必填 `title`、`type`、`priority`、`refs`、`files`、`complexity`、`done_when`
- 完成：`dow task done <ID>`；所有任务完成后 `/iterate` 才会归档本轮
- 任务测试通过后才会被标记完成；测试失败时任务保持未完成并生成 issue
