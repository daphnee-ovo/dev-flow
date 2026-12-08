# AGENTS.md

## Language Policy

- Use English consistently for default workflow prompts, skill metadata,
generated artifacts, build output, and new user-facing messages.
- Keep non-English text only in explicitly localized files, such as
`README.zh-CN.md`, or when preserving user-provided content.

## 注意事项

- 确保正式动工前工作区干净，如存在未提交改动，请向user确认，以免覆盖未提交变更。`.dev-doc/`属于追踪性文档，不属于需要确认的内容。
- 严禁更新 A agent 相关内容的时候导致 B agent的支持被破坏
- **可见性原则。**只对产品用户可见部分进行说明，不暴露内部细节。例如，task/issue创建的文件如何编号不需要暴露给产品用户，因为她们在使用dow操作时并不会接触这些细节。
- **代码头不再保留 FrameworkTree，只保留相关文档和注释。如发现当前所修改的代码文件存在FrameworkTree，直接一并删除。**

## 兼容性
- 默认除 `doctor` 外其他命令，都不做向前兼容。兼容只能由 `doctor --fix --global` 完成，即完成从旧版本向新版本的迁移(跨版本变更必须全局适配)。

## Test
- 禁止直接在开发环境测试导致开发环境的流程管理被污染。如需测试，需要在./tmp/test_target_project 中进行测试
- 禁止测试代码内嵌在生产代码文件中，测试代码存放位置为\`dow/tests/\`
- 禁止添加因为需求变更、功能调整等导致从A迁移向B，而验证A不会出现的测试。

## Hooks

由 `dow` 统一调度（`targets/<agent>/hooks.json`）：

- `UserPromptSubmit`: Codex 使用 `dow hooks context --codex-hook`，Claude 使用 `dow hooks context -H`
- `PreToolUse(Write|Edit|Bash)`: `dow hooks guard`
- `PostToolUse(Write|Edit)`: `dow hooks post-write`
- `Stop`: Codex 使用 `dow hooks save-changelog --codex-hook`，Claude 使用 `dow hooks save-changelog`

## Codex 兼容

- Codex 插件入口：`.codex-plugin/plugin.json`
- Codex skill 入口：组装后每个命令位于 `skills/<command>/SKILL.md`
- Codex 不支持直接注册 slash command；组装时会把 `plugin/commands/<command>.md` 转换为 `skills/<command>/SKILL.md`，并使用 skill 语义的触发描述
- Codex hooks 入口：`hooks.json`（调用 `PATH 中的` dow`（默认安装路径为` \~/.local/bin/dow`） hooks ...`）
- 命令中要求独立 agent 时，Codex 使用 `spawn_agent`，Claude Code 使用 `Agent`
- `/init` 更新项目级指令时，Codex 优先写 `AGENTS.md`，Claude Code 优先写 `CLAUDE.md`

## 开发辅助工具（devtools/）

`devtools/` 统一存放项目开发过程中使用的辅助脚本和工具，不随插件分发：


| 脚本                | 作用                                    |
| ----------------- | ------------------------------------- |
| `assemble.sh`     | 将共享命令和 agent 组装为 Claude、Codex、Kiro 产物 |
| `deploy-local.sh` | 编译并部署本地 agent 插件                      |


**修改 `plugin/commands/` 或 `plugin/agents/` 后必须执行 `bash devtools/assemble.sh all` 验证生成产物。**
