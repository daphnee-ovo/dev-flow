# Changelog

## 2026-10-17
- 00:38 feat: v0.4.0 beta-maintenance
- 01:13 feat: add verbose task and claim output
- 02:23 feat: unify task and issue show commands
- 18:40 fix: keep id and title first in show output
- 19:20 fix: parse heredoc writes in the guard instead of treating the raw command as a path
- 20:57 fix: match declared directory scope as a path prefix in the guard

## 2026-10-20
- 23:26 fix: Use the declared tsx runner for task-scoped JavaScript tests

## 2026-11-07
- 00:33 fix: Restore dashboard dependency graph behavior

## 2026-11-08
- 18:43 Merge branch 'feature/prompt' into beta
- 19:11 feat: move task test scope to a top-level field with command entries
- 19:17 feat: add doctor --global and make cross-version migration global-only
- 19:46 fix: fix field order in dow show task output
- 22:12 update dev-flow docs
- 22:20 feat: replace issue source with per-issue type
- 22:38 refactor: Switch task/issue filename validation to per-day files
- 23:29 refactor: store tasks and issues in per-day files
- 23:40 fix: ISSUE-I005：Test TASK-T052 fail:Compiling dev-flow v0.4.0 (/Users/xinyue/ballad/dev-flow/dow)
- 23:50 docs: make issue and task reference docs user-facing

## 2026-11-09
- 00:07 docs: Mark required fields and ID format in reference docs
- 00:37 refactor: Use spec enums in dashboard
- 16:28 refactor: generate task and issue contracts at build time
