use super::test_adapters::{self, TestTarget};
use super::test_config;
use super::test_execution::{
    execute_plans_with_progress, TestFailure, TestOutcome, TestProgress, TestSummary,
};
use crate::core::doc_root;
use crate::core::issue::{sync_test_issue, IssueCreateRecord};
use crate::error::DowError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestRunStatus {
    Pass,
    TestFailed,
    PreconditionFailed,
}

impl From<TestOutcome> for TestRunStatus {
    fn from(value: TestOutcome) -> Self {
        match value {
            TestOutcome::Pass => Self::Pass,
            TestOutcome::TestFailed => Self::TestFailed,
            TestOutcome::PreconditionFailed => Self::PreconditionFailed,
        }
    }
}

pub(crate) struct RunResult {
    pub(crate) status: TestRunStatus,
    pub(crate) summary: TestSummary,
    pub(crate) closed_issue: Option<String>,
}

pub(crate) struct TaskTestCheck {
    pub(crate) has_tests: bool,
    pub(crate) passed: bool,
    pub(crate) exit_code: i32,
    pub(crate) closed_issue: Option<String>,
}

pub(crate) fn check_task_test(task_id: &str) -> Result<Option<String>, DowError> {
    let target = TestTarget::Task(task_id.to_string());
    let result = execute_target(&target);
    if result.status == TestRunStatus::Pass {
        return Ok(result.closed_issue);
    }

    Err(DowError::new(
        failure_message(&result.summary),
        result.summary.exit_code(),
    ))
}

pub(crate) fn check_task_test_verbose(
    task_id: &str,
    on_progress: impl FnMut(TestProgress),
) -> TaskTestCheck {
    let target = TestTarget::Task(task_id.to_string());
    let result = execute_target_with_progress(&target, on_progress);
    TaskTestCheck {
        has_tests: result.summary.total > 0,
        passed: result.status == TestRunStatus::Pass,
        exit_code: result.summary.exit_code(),
        closed_issue: result.closed_issue,
    }
}

pub(crate) fn execute_target(target: &TestTarget) -> RunResult {
    execute_target_with_progress(target, |_| {})
}

pub(crate) fn execute_target_with_progress(
    target: &TestTarget,
    on_progress: impl FnMut(TestProgress),
) -> RunResult {
    let project_root = doc_root::project_root();
    let config = match test_config::load(&project_root) {
        Ok(config) => config,
        Err(error) => {
            return precondition_result("test.ci", error.to_string(), on_progress);
        }
    };

    let plans = match test_adapters::build_plans(target, &project_root, config.as_ref()) {
        Ok(plans) => plans,
        Err(error) => {
            return precondition_result("test target", error.to_string(), on_progress);
        }
    };

    let summary = execute_plans_with_progress(&plans, on_progress);
    let status = TestRunStatus::from(summary.outcome());
    let closed_issue = if status != TestRunStatus::PreconditionFailed {
        sync_test_issue_for_target(target, &summary, &project_root, status)
    } else {
        None
    };

    RunResult {
        status,
        summary,
        closed_issue,
    }
}

fn failure_message(summary: &TestSummary) -> String {
    summary
        .failures
        .iter()
        .map(TestFailure::raw_message)
        .collect::<Vec<_>>()
        .join("\n")
}

fn precondition_result(
    label: &str,
    message: String,
    mut on_progress: impl FnMut(TestProgress),
) -> RunResult {
    on_progress(TestProgress::Started {
        label: label.to_string(),
    });
    on_progress(TestProgress::Output {
        text: format!("{}\n", message),
    });
    on_progress(TestProgress::Finished {
        label: label.to_string(),
        outcome: TestOutcome::PreconditionFailed,
    });

    let failure = TestFailure {
        label: label.to_string(),
        command: String::new(),
        files: vec![],
        stdout: String::new(),
        stderr: message,
        precondition: true,
    };
    RunResult {
        status: TestRunStatus::PreconditionFailed,
        summary: TestSummary {
            total: 1,
            passed: 0,
            test_failed: 0,
            precondition_failed: 1,
            failures: vec![failure],
        },
        closed_issue: None,
    }
}

fn sync_test_issue_for_target(
    target: &TestTarget,
    summary: &TestSummary,
    project_root: &std::path::Path,
    status: TestRunStatus,
) -> Option<String> {
    let target_id = match target {
        TestTarget::Full => "TASK-T00".to_string(),
        TestTarget::Task(id) => crate::core::item_id::normalize_full(id),
    };
    let record = if status == TestRunStatus::TestFailed {
        let failures: Vec<_> = summary
            .failures
            .iter()
            .filter(|failure| !failure.precondition)
            .collect();
        if failures.is_empty() {
            None
        } else {
            let summary_text = failure_summary(failures[0]);
            let location = failures[0]
                .files
                .first()
                .cloned()
                .unwrap_or_else(|| failures[0].label.clone());
            let reproduce = failures
                .iter()
                .map(|failure| {
                    if failure.command.is_empty() {
                        failure.label.clone()
                    } else {
                        format!("{}: {}", failure.label, failure.command)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            Some(IssueCreateRecord {
                title: format!("Test {} fail:{}", target_id, summary_text),
                severity: "P1".to_string(),
                location,
                desc: failures
                    .iter()
                    .map(|failure| format!("{}: {}", failure.label, failure.raw_message()))
                    .collect::<Vec<_>>()
                    .join("\\n"),
                reproduce: format!("{}\nproject_root: {}", reproduce, project_root.display()),
                issue_type: "test".to_string(),
                files_modify: failures
                    .iter()
                    .flat_map(|failure| failure.files.clone())
                    .collect(),
                files_create: vec![],
            })
        }
    } else {
        None
    };

    match sync_test_issue(&target_id, record) {
        Ok(closed_issue) => closed_issue,
        Err(error) => {
            eprintln!("[dev-flow] failed to sync test ISSUE: {}", error);
            None
        }
    }
}

fn failure_summary(failure: &TestFailure) -> String {
    failure
        .raw_message()
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("test failure")
        .chars()
        .take(120)
        .collect()
}
