---
description: Start TASK phase — task decomposition
allowed-tools: Agent, Bash, Read, Write, Edit, AskUserQuestion
---

# TASK — Task Decomposition

## Pre-checks (mode-aware)

1. Read development mode from STATUS.yaml
2. Decide input source by mode:
   - **full/quick mode**: check if `<DOC_ROOT>/SPEC.md` exists, if not stop, tell user to execute /spec first
   - **fast mode**: SPEC.md not required, use user description + project context as input
3. Generate project context: `dow hooks context`

## Complexity Routing

Main agent assesses SPEC complexity to choose execution mode:

### Low complexity (default)
Main agent decomposes tasks directly. Applies when:
- Single module or linear flow
- Interfaces are well-defined
- No circular dependencies or shared state

### High complexity (adversarial mode)
Spawn subagent adversarial mode. Signals:
- Multi-module cross-dependencies
- Interfaces not yet defined
- Shared state between modules
- Circular dependencies

## Low Complexity Execution

Main agent directly:
1. Read SPEC, understand technical solution
2. Decompose by vertical slices (end-to-end features)
3. Define done_when for each task (must be objectively verifiable)
4. Assess priorities and dependencies
5. Create tasks via `dow task create`
6. Present to user for confirmation

## High Complexity Execution (Adversarial Mode)

1. Spawn Agent A (task decomposer) — breaks down tasks based on SPEC
2. Spawn Agent B (task-challenger, read `plugin/agents/task-challenger-agent.md`) — reviews decomposition
3. Iteration loop:
   - A revises based on B's findings
   - B does full review of latest decomposition
   - Convergence: B outputs empty findings → done; max 5 rounds
4. Main agent receives final result, creates tasks via `dow task create`
5. Present to user for confirmation

## Decomposition Principles

**High cohesion — one task, one module/function/feature**:
- Each task covers exactly one module, function, or feature.
- When the work appears to exceed the current scope, classify the extra content first:
  - **Directly related** — belongs to the same module/function and stays within the current task boundary.
  - **Prerequisite** — required by this task but owned by another module; it becomes a separate upstream task.
  - **Downstream** — depends on this task's output; it becomes a separate later task.
- Extend the current task only when the addition is directly related, preserves cohesion, and leaves `complexity` unchanged. Update `files` and `done_when` together with the scope.
- Otherwise create a new task and wire the chain with `depends_on` (prerequisite → current → downstream).

**Prioritize vertical slices** (end-to-end features):
- "Implement user registration: form + validation + API + database + success message"
- After completion there's verifiable effect

**Infrastructure/config tasks can be split by module**:
- Scripts, templates, docs tasks split by file/component is reasonable
- Key is each task independently verifiable

**Red Flags**:
- done_when is "complete" or "implemented" → must specify as executable verification command or check condition
- A task title needs "and" to list unrelated modules/functions → split it and express the relationship via `depends_on`
- Single task can't be independently verified after completion → either merge upstream/downstream or add verification means
- No dependencies marked → add them
- Circular dependencies exist → reorganize

## Task refs

`refs` is a required string list recording why a task exists and the requirements
it must follow. Include at least one entry; every entry must be non-empty.

- `SPEC-*`: the complete code must match a definition in the current `SPEC.md`.
  Read and follow the referenced specification.
- Other strings: mark direct user requests with `user-request`, or state
  additional task requirements not covered by SPEC.

JSON: `"refs": ["SPEC-AC-001", "user-request"]`. CLI uses the same JSON list,
quoted for the shell:

```bash
dow task update T001 --refs '["SPEC-AC-001", "user-request"]'
```

Document validation rejects unknown SPEC codes and unavailable SPEC files,
blocking validating commands such as `claim` and `iterate`. Plain-text entries
do not require SPEC. Updates replace the whole list.

Only `dow doctor --fix --global` migrates legacy sources. Supply missing or
invalid sources explicitly with `dow task update`; migration does not invent them.

## Task File Format

Get format via `dow task schema`. Create via `dow task create`.

Task file scope uses one nested JSON object. `create` and `modify` are
individually optional, but at least one must contain a non-empty path; `test`
is optional and lists test file paths or shell commands:

```bash
dow task create --title "Add auth" --type feat --priority P1 --refs '["SPEC-AC-001", "user-request"]' \
  --files '{"modify":["src/auth.rs"]}' \
  --test "tests/auth.rs,bash tests/auth_e2e.sh" \
  --depends-on "" --complexity S --done-when "auth works"
```

For stdin JSON, put the file scope under the `files` key and the test list under
the `test` key. The legacy `files_modify`/`files_create`/`files_test` fields and
`--files-*` flags are not accepted.

**Batch creation**: pipe a JSON array to stdin to create multiple tasks at once:
```bash
echo '[{"title":"Task A","type":"feat","priority":"P0","refs":["SPEC-AC-001","user-request"],"files":{"modify":["src/a.rs"]},"test":["tests/a.rs"],"depends_on":[],"parallel":false,"complexity":"S","done_when":["Task A is complete"]},{"title":"Task B","type":"fix","priority":"P1","refs":["SPEC-AC-001","user-request"],"files":{"modify":["src/b.rs"]},"depends_on":["TASK-T001"],"parallel":false,"complexity":"S","done_when":["Task B is complete"]}]' | dow task create
```
This is the preferred method when decomposing multiple tasks — one command instead of N.

Create and update failures report all missing or invalid fields in one response.
JSON batch errors include the record index, and malformed JSON reports its line
and column. Use 'dow task schema' for the authoritative field names, types, and
allowed values.

**Incremental update**: array fields support `+item` (append) / `-item` (remove) syntax:
```bash
dow task update T001 --files '{"modify":["+new.rs","-old.rs"]}'
dow task update T001 --done-when "+新验收标准"
```
Without `+`/`-` prefix = full replacement. Applies to the nested `files`
categories, `test`, `depends_on`, and `done_when`.

## After Completion

1. Confirm task files written
2. Update STATUS.yaml: current phase → TASK
3. Prompt user: after confirming task list, STATUS will switch to DEV, start development

When a Task is completed during DEV, dow task done TASK-ID first runs
dow test TASK-ID. A failed test or failed prerequisite leaves the Task
checkbox and filename unchanged. An empty `test` list passes. For
multiple IDs, processing is sequential; earlier successful IDs remain done if
a later ID fails.

## Notes

- Main agent executes directly for low complexity (no subagent needed)
- High complexity uses adversarial subagents for quality assurance
- Task decomposition does not need audit step (SPEC audit already covered design quality; Task close tests and full test verify execution)
