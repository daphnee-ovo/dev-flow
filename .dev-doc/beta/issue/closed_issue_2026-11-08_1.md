---
nums: 1
---

- [x] ISSUE-I002：Test TASK-T023 fail:running 34 tests
  - type: test
  - severity: P1
  - location：dow/tests/test_dow_issue.rs
  - description：running 34 tests
    test test_issue_create_batch_json_groups_by_source ... ok
    test test_issue_create_auto_increments_id ... ok
    test test_issue_close_already_closed ... ok
    test test_issue_close ... ok
    test test_issue_close_multi_item_file_partial ... ok
    test test_issue_close_accepts_short_id ... ok
    test test_issue_create_batch_validation_is_atomic ... ok
    test test_issue_create_invalid_severity ... ok
    test test_issue_create_json_reports_batch_errors_and_fix_lifecycle ... ok
    test test_issue_create_missing_title ... ok
    test test_issue_create_rejects_fix_in_json ... ok
    test test_issue_create_rejects_mixed_cli_and_stdin ... ok
    test test_issue_create_rejects_unscoped_files ... ok
    test test_issue_create_reports_all_missing_cli_fields ... ok
    test test_issue_create_with_optional_files ... ok
    test test_issue_create_with_flags ... ok
    test test_issue_create_with_stdin_json ... ok
    test test_issue_list_all ... ok
    test test_issue_list_empty ... ok
    test test_issue_list_human_format ... ok
    test test_issue_list_shows_open_only ... ok
    test test_issue_reopen_not_closed ... ok
    test test_issue_list_human_format_omits_empty_title ... ok
    test test_issue_reopen_preview ... ok
    test test_issue_schema ... ok
    test test_issue_reopen_wrong_token ... ok
    test test_issue_reopen_with_confirm ... ok
    test test_issue_show_closed ... FAILED
    test test_issue_show ... FAILED
    test test_issue_show_not_found ... ok
    test test_issue_show_accepts_short_id ... ok
    test test_issue_update_nested_files_incremental ... ok
    test test_issue_update_and_close_explain_fix_lifecycle ... ok
    test test_issue_update_rejects_task_test_scope ... ok
    
    failures:
    
    ---- test_issue_show_closed stdout ----
    
    thread 'test_issue_show_closed' (8718817) panicked at tests/test_dow_issue.rs:773:5:
    assertion `left == right` failed
      left: Null
     right: "patched"
    
    ---- test_issue_show stdout ----
    
    thread 'test_issue_show' (8718807) panicked at tests/test_dow_issue.rs:729:5:
    assertion `left == right` failed
      left: Null
     right: "src/parser.rs:42"
    note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
    
    
    failures:
        test_issue_show
        test_issue_show_closed
    
    test result: FAILED. 32 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.82s
    Blocking waiting for file lock on package cache
        Blocking waiting for file lock on package cache
        Blocking waiting for file lock on package cache
    warning: unused variable: `filename`
       --> src/commands/rollback.rs:364:22
        |
    364 | fn rebuild_task_file(filename: &str, tasks: &[&archive_db::TaskRecord]) -> String {
        |                      ^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_filename`
        |
        = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default
    
    warning: value assigned to `in_entry` is never read
       --> src/dashboard/server.rs:638:5
        |
    638 |     in_entry = false;
        |     ^^^^^^^^^^^^^^^^
        |
        = help: maybe it is overwritten before being read?
        = note: `#[warn(unused_assignments)]` (part of `#[warn(unused)]`) on by default
    
    warning: function `get_claim_agent_id` is never used
      --> src/core/claim.rs:90:8
       |
    90 | pub fn get_claim_agent_id(doc_root: &Path) -> Option<String> {
       |        ^^^^^^^^^^^^^^^^^^
       |
       = note: `#[warn(dead_code)]` (part of `#[warn(unused)]`) on by default
    
    warning: function `add_claims` is never used
       --> src/core/claim.rs:201:8
        |
    201 | pub fn add_claims(doc_root: &Path, ids: &[String]) -> std::io::Result<()> {
        |        ^^^^^^^^^^
    
    warning: function `add_claims_with_agent` is never used
       --> src/core/claim.rs:205:8
        |
    205 | pub fn add_claims_with_agent(
        |        ^^^^^^^^^^^^^^^^^^^^^
    
    warning: field `renames` is never read
      --> src/core/renumber.rs:21:9
       |
    17 | pub struct RenumberResult {
       |            -------------- field in this struct
    ...
    21 |     pub renames: Vec<(u32, u32)>,
       |         ^^^^^^^
    
    warning: `dev-flow` (bin "dow") generated 6 warnings (run `cargo fix --bin "dow" -p dev-flow` to apply 1 suggestion)
    warning: function `setup_dev_doc` is never used
      --> tests/common/mod.rs:39:8
       |
    39 | pub fn setup_dev_doc(dir: &Path, phase: &str, mode: &str) {
       |        ^^^^^^^^^^^^^
       |
       = note: `#[warn(dead_code)]` (part of `#[warn(unused)]`) on by default
    
    warning: `dev-flow` (test "test_dow_issue") generated 1 warning
        Finished `test` profile [unoptimized + debuginfo] target(s) in 0.87s
    warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
    note: to see what the problems were, use the option `--future-incompat-report`, or run `cargo report future-incompatibilities --id 1`
         Running tests/test_dow_issue.rs (target/debug/deps/test_dow_issue-38ef86cc5dbffbbe)
    error: test failed, to rerun pass `--test test_dow_issue`
  - reproduce：cargo test --manifest-path '/Users/xinyue/ballad/dev-flow/dow/Cargo.toml' --test 'test_dow_issue'
    project_root: /Users/xinyue/ballad/dev-flow
  - fix：Aligned test_issue_show/test_issue_show_closed with dow show field selection (-v / --fields); all tests pass; issue spawned by an earlier TASK-T023 verification run
  - files_modify: [dow/tests/test_dow_issue.rs]
  - files_create: []
