---
source: audit
nums: 1
---

- [ ] ISSUE-I009：Remove cross-command dependencies in item display
  - severity: P2
  - location：dow/src/commands/show.rs:154
  - description：The shared show command calls task and issue command modules to retrieve item details, and task, issue, and claim commands delegate to the show command. Shared item display and retrieval behavior should be organized without cross-feature command dependencies. The show-to-task and show-to-issue dependencies existed before the current parity changes; the claim delegation was changed during the shared-core refactor.
  - reproduce：Inspect the command module calls in show.rs, task.rs, issue.rs, and claim.rs, then trace item retrieval and display across the modules.
  - fix：
  - files_modify: [dow/src/core/, dow/src/commands/show.rs, dow/src/commands/task.rs, dow/src/commands/issue.rs, dow/src/commands/claim.rs]
