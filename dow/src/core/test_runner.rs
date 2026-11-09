use super::test_adapters::{self, TestTarget};
use super::test_config;
use super::test_execution::{
    execute_plans_with_progress, TestFailure, TestOutcome, TestProgress, TestSummary,
};
use crate::core::doc_root;
use crate::core::issue::{create_issue_batch, IssueCreateRecord};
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
}

pub(crate) struct TaskTestCheck {
    pub(crate) has_tests: bool,
    pub(crate) passed: bool,
    pub(crate) exit_code: i32,
}

pub(crate) fn check_task_test(task_id: &str) -> Result<(), DowError> {
    let target = TestTarget::Task(task_id.to_string());
    let result = execute_target(&target);
    if result.status == TestRunStatus::Pass {
        return Ok(());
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
    }
}

pub(crate) fn execute_target(target: &TestTarget) -> RunResult {
    execute_target_with_progress(target, |_| {})
}

fn execute_target_with_progress(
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
    if status == TestRunStatus::TestFailed {
        create_test_issues(target, &summary, &project_root);
    }

    RunResult { status, summary }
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
    }
}

fn create_test_issues(target: &TestTarget, summary: &TestSummary, project_root: &std::path::Path) {
    let task_id = match target {
        TestTarget::Full => None,
        TestTarget::Task(id) => Some(id.as_str()),
    };
    let records: Vec<IssueCreateRecord> = summary
        .failures
        .iter()
        .filter(|failure| !failure.precondition)
        .map(|failure| {
            let summary_text = failure_summary(failure);
            let title = match task_id {
                Some(id) => format!("Test {} fail:{}", id, summary_text),
                None => format!("Test fail:{}", summary_text),
            };
            let location = failure
                .files
                .first()
                .cloned()
                .unwrap_or_else(|| failure.label.clone());
            let reproduce = if failure.command.is_empty() {
                format!("project_root: {}", project_root.display())
            } else {
                format!(
                    "{}\nproject_root: {}",
                    failure.command,
                    project_root.display()
                )
            };
            IssueCreateRecord {
                title,
                severity: "P1".to_string(),
                location,
                desc: failure.raw_message(),
                reproduce,
                issue_type: "test".to_string(),
                files_modify: failure.files.clone(),
                files_create: vec![],
            }
        })
        .collect();

    if records.is_empty() {
        return;
    }
    if let Err(error) = create_issue_batch(records) {
        eprintln!("[dev-flow] failed to create test ISSUE: {}", error);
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
