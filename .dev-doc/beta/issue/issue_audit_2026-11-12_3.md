---
source: audit
nums: 1
---

- [ ] ISSUE-I010：Correct the dashboard API discovery endpoint address
  - severity: P2
  - location：dow/src/dashboard/api_v1.rs:132
  - description：The API discovery response lists GET /api/v1/ as its own address, but that path returns HTTP 404. GET /api/v1 returns the discovery response successfully. The advertised path existed before the current parity changes.
  - reproduce：Start the dashboard in an isolated project. Request GET /api/v1 and GET /api/v1/; compare the responses with the discovery endpoint path advertised by GET /api/v1.
  - fix：
  - files_modify: [dow/src/dashboard/api_v1.rs, dow/src/dashboard/server.rs]
