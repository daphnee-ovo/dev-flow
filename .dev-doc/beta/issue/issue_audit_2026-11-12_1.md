---
source: audit
nums: 1
---

- [ ] ISSUE-I007：Preserve issue entry content when updating or closing
  - severity: P2
  - location：dow/src/core/issue.rs:564
  - description：Issue updates rebuild an entry from recognized fields and skip its remaining lines, which can discard unrecognized content. Dashboard close requests that include a fix use the same reconstruction, while the CLI updates and closes in separate operations. Review the shared backend flow and preserve existing content.
  - reproduce：In an isolated project, add an extra field or comment to an issue entry, then update the issue through the CLI or close it through Dashboard with a fix. Inspect whether the extra content remains; this scenario has been identified by code inspection and has not yet been reproduced.
  - fix：
  - files_modify: [dow/src/core/issue.rs, dow/src/dashboard/api_v1.rs]
