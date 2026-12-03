# dev-flow 流程规范

## 目录结构

```
.dev-doc/
├── archive.db                             # 归档数据库（SQLite）
└── <branch>/                              # 多分支模式（如 main/、feature-x/）
    ├── STATUS.yaml                        # 项目状态
    ├── CHANGELOG.md                       # 追加式会话日志
    ├── BRAINSTORM.md                      # 头脑风暴记录
    ├── PRD.md                             # 产品需求文档
    ├── SPEC.md                            # 技术规范
    ├── task/                              # 任务清单（按天单文件）
    │   └── task_<YYYY-MM-DD>.md                # 当天任务（含未完成/已完成条目）
    └── issue/                             # 问题追踪
        └── issue_<YYYY-MM-DD>.md               # 当天 issue（含未关闭/已关闭条目）
```

## 多分支模式

所有项目默认使用多分支模式：`DOC_ROOT=.dev-doc/<当前分支名>`。`dow init` 自动检测当前 git 分支并创建对应子目录。

检测规则：从当前工作目录向上查找最近的 `.dev-doc/`，将其所在目录作为项目根；如果不存在工作流根，则使用当前工作目录。随后在该根目录下按当前分支解析 `DOC_ROOT=.dev-doc/<当前分支名>`。不得因为父 Git 仓库存在 `.dev-doc/` 而跨项目写入。

## 文件命名规范

### 主文档

全大写，固定名称，不带日期：

| 文件 | 内容 | 产出命令 |
|------|------|----------|
| `STATUS.yaml` | 阶段、模式、版本、时间戳 | `dow init` 创建，`dow status` 更新 |
| `CHANGELOG.md` | 追加式会话日志 | `dow hooks save-changelog` |
| `BRAINSTORM.md` | 头脑风暴探索记录 | `/brainstorm` |
| `PRD.md` | 产品需求（MoSCoW 优先级） | `/prd` |
| `SPEC.md` | 技术规范（架构、接口、数据模型） | `/spec` |

### Task 文件命名

**格式**：`task_<YYYY-MM-DD>.md`

- `YYYY-MM-DD`：创建日期；同一天多次 `dow task create` 追加到同一文件
- 完成状态只由 checkbox 表达，文件名不随状态变化

**示例**：
```
task/
├── task_2026-05-15.md                     # 5月15日的任务（混合状态）
└── task_2026-05-16.md                     # 5月16日的任务
```

### Task 文件内容格式

遵循 `references/binary/.dev-doc/task-spec.toml` 定义的字段契约（可用 `dow task schema` 查看渲染结果）。

`refs` is a required list of non-empty strings recording task sources and governing requirements. Include at least one entry. `SPEC-*` entries must exactly match definitions in the current `SPEC.md`; other strings describe direct user requests or additional task requirements. Document validation rejects unknown codes and unavailable SPEC files, blocking commands such as `claim` and `iterate`. Plain-text entries do not require SPEC.

JSON: `"refs": ["SPEC-AC-001", "user-request"]`. CLI: `--refs '["SPEC-AC-001", "user-request"]'`. Updating refs replaces the whole list. Only `dow doctor --fix --global` migrates existing task and archive sources; missing sources require the actual basis to be supplied.

**状态标记**：`- [ ]` 未完成，`- [x]` 已完成

**Complexity 与工作模型**：

`dow hooks context` 输出的 items 中嵌入 complexity 标记（如 `TASK-T002[M]: xxx`），用于指导 DEV 阶段选择执行模型：S→简单模型，M→正常或高级模型，L→高级模型。

**完成规则**：
- 完成状态只由 checkbox 表达，文件不重命名
- `/iterate` 时把已勾选条目写入 `.dev-doc/archive.db`，未勾选条目留在原文件；文件没有剩余条目时删除
- audit 模式只归档已勾选条目，未勾选条目带入下一轮
- 历史任务通过 `dow archive tasks` 查询

### Issue 文件命名

**格式**：`issue_<YYYY-MM-DD>_<seq>.md`

- `YYYY-MM-DD`：创建日期
- `seq`：当天序号（从 1 开始，按 date 计数；一次 `dow issue create` 批量写入同一文件）
- 每个 issue 条目持有 `type` 字段：`test` / `other` / `audit`（`test` 由 `dow test` 创建，`audit` 由审计创建，其余为 `other`）

**关闭状态**：只由条目 checkbox 表达，文件名不随状态变化

**示例**：
```
issue/
├── issue_2026-05-14.md                     # 5月14日的 issue（可含多个，含已关闭条目）
└── issue_2026-05-15.md                     # 5月15日创建
```

**创建新 issue**：通过 `dow issue create`（JSON 或参数形式）创建，同一天追加到当天文件，格式可先用 `dow issue schema` 查询。输入统一使用嵌套 `files` 对象：CLI 传 `--files '{"modify":["src/a.rs"]}'`，stdin JSON 将其放在顶层 `files` 下；`create`、`modify` 至少一个必须包含非空路径。生成的 Markdown 仍保持现有 `files_modify`/`files_create` 字段。

**关闭 issue**：将条目 checkbox 勾选为 `[x]`（`dow issue close` 或手动编辑），文件不重命名。

### Archive 存储

**格式**：`.dev-doc/archive.db`（SQLite）

- `version`：当前版本号，从 VERSION 文件读取
- `topic`：由用户在 `/iterate` 时指定，简短描述本轮主题
- 归档内容：已勾选的 task 条目、已关闭 issue 条目、CHANGELOG.md、BRAINSTORM.md、PRD.md、SPEC.md
- 写入 SQLite 后源 task、已关闭 issue、CHANGELOG 和阶段文档删除或重置
- 未关闭 issue 留在当前 `issue/` 带入下一轮
- 历史内容通过 `dow archive list/show/tasks/issues/doc/stats` 查询

## 开发模式

### 标准模式

| 模式 | 流程 | 适用场景 |
|------|------|----------|
| `full` | PRD → SPEC → TASK → DEV → TEST → ITERATE | 完整需求周期 |
| `quick` | SPEC → TASK → DEV → TEST → ITERATE | 需求已明确 |
| `fast` | TASK → DEV → TEST → ITERATE | 方案已确定 |
| `mvp` | SPEC → TASK → DEV → ITERATE | 快速验证，跳过 TEST |

### audit 模式

**格式**：`audit/<previous>`（如 `audit/quick`、`audit/full`）

**触发规则**：
- 非 DEV 阶段创建 issue 文件（`issue/issue_*.md`）时，由 `dow hooks post-write` 自动触发
- 不支持手动通过 `/mode` 设置

**行为**：
- 进入 audit 模式时：保存当前 mode 至 `audit/<当前mode>`，将 phase 强制设为 DEV
- audit 模式下 DEV 阶段提示 `issue → 用户显式调用 /fix → /iterate 恢复原模式`
- `/iterate` 时跳过 task 完成度检查（因为 audit 模式可能没有 task）
- `/iterate` 完成后自动恢复为 `audit/` 后的原模式（如 `audit/quick` → 恢复为 `quick`）
- 恢复后 phase 按原模式规则重置（full→PRD, quick/mvp→SPEC, fast→TASK）

## VERSION 机制

### VERSION 文件

dev-flow 项目根目录下的 `VERSION` 文件是版本号的**单一真相源**（Single Source of Truth）。项目根由最近的 `.dev-doc/` 祖先确定，不默认使用父 Git 仓库根目录。

- 格式：`major.minor.patch`（如 `2.6.1`）
- 纯文本文件，仅包含版本号字符串

### 版本操作（`/iterate` 时自动执行）

由 `dow iterate` 自动完成：归档、bump VERSION、commit、tag。

### dow hooks context 输出

JSON 格式，包含以下字段：

| 字段 | 说明 |
|------|------|
| version | VERSION 文件中的版本号 |
| version_tag | `tagged`（git tag 已存在）/ `no-tag`（开发中） |
| mode | 当前开发模式 |
| phase | 当前阶段 |
| exec_mode | 执行模式（step/continuous） |
| doc_root | 文档根目录路径 |
| tasks | `{total, done, by_priority}` |
| issues | 未关闭 issue 数 |
| current_items | 当前最高优先级的 task 或 issue 列表 |
| last_changelog | 最近一条 CHANGELOG 条目 |

DEV 阶段无活跃 task 且无 open issue 时，输出 `{blocked: true, reasons: [...]}`。

## 生命周期规则

| 文件 | 创建时机 | 更新时机 | 归档时机 |
|------|----------|----------|----------|
| STATUS.yaml | `dow init` 或 `/mode` | 阶段转换时 `dow status` 更新 | 不归档（原地更新） |
| CHANGELOG.md | `dow hooks save-changelog` | 每次会话结束追加 | `dow iterate` 时归档 |
| BRAINSTORM.md | `/brainstorm` | brainstorm 过程中 | `dow iterate` 时归档 |
| PRD.md | `/prd` | 用户反馈修改 | `dow iterate` 时归档 |
| SPEC.md | `/spec` | 用户反馈修改 | `dow iterate` 时归档 |
| task/*.md | `/task` | 开发中勾选（文件不重命名） | `dow iterate` 时仅归档已勾选条目；未勾选条目留在文件（iterate 前阻断保证全完成） |
| issue/*.md | `dow test` `/issue` | 用户显式调用 `/fix` 后，使用 `dow issue update --fix` 记录修复，再用 `dow issue close` 勾选并撤销 claim；禁止手动修改 checkbox | 已勾选条目归档，未勾选条目保留 |

## 初始化

```bash
dow init --name <项目名> --mode <mode>
```

自动创建 `.dev-doc/<branch>/{issue,task}`、`STATUS.yaml`、`CHANGELOG.md`、根目录 `VERSION`（多分支格式：`(<branch>)<semver>`）。归档使用 SQLite（`.dev-doc/archive.db`），不再创建 `archive/` 目录。

## 临时文件

临时文件统一放在项目根目录的本地临时目录下。若项目已有 `tmp` 或 `temp`，沿用已有目录；两者都不存在时，默认使用 `tmp`：

```
tmp 或 temp
├── debug_output.log
├── export_2026-05-15.csv
└── ...
```

- 选用的本地临时目录应加入 `.gitignore`
- **禁止写入系统临时目录**——所有临时文件必须放在项目内 `tmp` 或 `temp` 下，确保可追溯、可清理
- 不要在 `.dev-doc/`、`tests/`、`src/` 中存放临时文件
- 会话结束或问题解决后可清理，不做持久化

## 开发辅助工具（devtools/）

项目开发过程中使用的辅助脚本和工具统一放在 `devtools/` 目录下，不随产品分发。

```
devtools/
├── sync-skill.sh       # 同步 SKILL.md 到各副本位置
├── sync-plugin.sh      # 同步项目到插件缓存
├── ...                 # 其他辅助脚本
```

### 规范

- **归属原则**：有持续使用价值的辅助脚本放 `devtools/`，一次性/临时脚本放 `tmp/`
- **命名**：文件名应体现功能（动词-名词 或 功能描述），如 `sync-skill.sh`、`check-links.sh`
- **版本控制**：`devtools/` 纳入版本控制，`tmp/` 不纳入
- **不放入 devtools/ 的内容**：产品运行时脚本（放 `scripts/`）、构建脚本（放项目根或 `scripts/`）、测试脚本（放 `tests/`）

## 测试代码规范

### 位置

测试代码统一放在项目根目录 `tests/` 下，按模块分子目录：

```
tests/
├── auth/
│   ├── test_login.py
│   ├── test_register.py
│   └── test_token.py
├── api/
│   ├── test_users.py
│   └── test_orders.py
├── db/
│   └── test_migrations.py
└── conftest.py                # 共享 fixtures（如适用）
```

### 命名规则

- 文件名：`test_<模块名>.py`
- 目录名：与源码模块对应（如 `src/auth/` → `tests/auth/`）
- 测试函数：`test_<行为描述>()`，如 `test_login_with_invalid_email()`

### 与 dev-flow 的关系

| 阶段 | 测试要求 |
|------|----------|
| `dow test TASK-ID` | 运行 Task 关联的 test |
| `dow test` | 运行项目全量测试 |
| `/fix` | 仅在用户显式调用后运行；修复后运行相关测试，记录 fix，并使用 `dow issue close` 关闭 |

### 测试文件创建时机

- SPEC 中定义了接口/行为 → TASK 阶段拆出"编写测试"任务
- DEV 阶段实现功能时同步编写测试
- Task 关闭前由 `dow task done TASK-ID` 自动调用 `dow test TASK-ID`
- `dow test` 的失败输出由 CLI 原样返回并创建 `type: test` ISSUE；前置条件失败不创建 ISSUE
