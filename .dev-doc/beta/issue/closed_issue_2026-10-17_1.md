---
nums: 1
---

- [x] ISSUE-I001：guard misparses heredoc Bash writes as a filesystem path
  - type: audit
  - severity: P1
  - location：dow/src/hooks/guard.rs:1236
  - description：tokenize_shell returns None for heredoc syntax, so extract_write_targets_from_command falls back to returning the raw command string as a write target. The guard then evaluates that string as a path: legitimate writes are denied with a nonsense path plus a bogus dow task update --files suggestion, and in DEV with a claim the raw string can accidentally satisfy the ends_with file-scope check and be allowed. Also reached by other unparsable syntax such as command substitution, backticks, process substitution and unbalanced quotes.
  - reproduce：1) init test project, phase TASK. 2) Bash payload printf x > tmp/a.md: allowed. 3) Bash payload heredoc redirect to tmp/a.md: denied, and the reason interpolates the whole command as a path. 4) DEV plus claim with declared scope tmp/a.md: heredoc redirect to tmp/a.md is allowed via ends_with, heredoc redirect to docs/other.md is denied with the raw command as the path. Verified on dow 0.4.1, macOS.
  - fix：Root cause: tokenize_shell returned None for heredoc and herestring syntax, and extract_write_targets_from_command fell back to returning the raw command string as a write target, so the command text was evaluated as a filesystem path (and in DEV the ends_with file-scope check could accidentally allow it). Fix: tokenize_shell now parses heredoc (<<), tab-stripping heredoc (<<-) and herestring (<<<), skips heredoc bodies that are data instead of syntax, and treats newline as a command separator; the raw-command fallback is gone and is replaced by a GuardTargets enum whose UnparseableBash variant denies with an explicit reason instead of a fabricated path. Regression tests: dow/tests/test_guard_bash_targets.rs, 7 cases that all fail on HEAD and pass with the fix. Verified: cargo test --test test_guard_bash_targets 7 passed, --test test_dow_branch and --test test_guard_phase 28 passed, cargo clippy adds no new warnings, rustfmt clean on both touched files. Pre-existing unrelated failures: core::process unit tests test_find_stable_ancestor_returns_some and test_is_process_alive_self, because ps is blocked in this sandbox environment.
  - files_modify: [dow/src/hooks/guard.rs]
  - files_create: [dow/tests/test_guard_bash_targets.rs]
