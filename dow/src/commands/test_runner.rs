use crate::cli::TestArgs;
use crate::core::test_adapters::TestTarget;
use crate::core::test_execution::{TestFailure, TestOutcome, TestProgress};
use crate::core::test_runner::{
    execute_target, execute_target_with_progress, RunResult, TestRunStatus,
};
use crate::error::DowError;
use crate::output;
use serde::Serialize;
use std::io::{self, Write as _};

#[derive(Serialize)]
struct TestOutput<'a> {
    target: &'a str,
    outcome: &'static str,
    total: usize,
    passed: usize,
    test_failed: usize,
    precondition_failed: usize,
    failures: &'a [TestFailure],
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
}

pub fn run(args: TestArgs, human: bool) -> Result<i32, DowError> {
    let verbose = args.verbose;
    let target = match args.task_id {
        Some(task_id) => {
            let Some(parsed_id) = crate::core::item_id::parse(&task_id) else {
                return Err(DowError::new(
                    format!("Invalid task ID: {}. Use TASK-T001 or T001.", task_id),
                    2,
                ));
            };
            if parsed_id.kind != crate::core::item_id::ItemKind::Task {
                return Err(DowError::new(
                    format!("{} is not a task ID; dow test requires a task ID.", task_id),
                    2,
                ));
            }
            TestTarget::Task(parsed_id.full())
        }
        None => TestTarget::Full,
    };
    let result = if verbose {
        let mut output_needs_newline = false;
        execute_target_with_progress(&target, |progress| {
            print_verbose_test_progress(target_label(&target), &mut output_needs_newline, progress)
        })
    } else {
        execute_target(&target)
    };
    print_result(&target, &result, human);
    Ok(result.summary.exit_code())
}

fn target_label(target: &TestTarget) -> &str {
    match target {
        TestTarget::Full => "full",
        TestTarget::Task(id) => id.as_str(),
    }
}

pub fn print_verbose_test_progress(
    task_id: &str,
    output_needs_newline: &mut bool,
    progress: TestProgress,
) {
    let stdout = io::stdout();
    let mut stdout = stdout.lock();

    match progress {
        TestProgress::Started { label } => {
            if *output_needs_newline {
                let _ = writeln!(stdout);
                *output_needs_newline = false;
            }
            let _ = writeln!(stdout, "[dev-flow] {} {}", task_id, label);
        }
        TestProgress::Output { text } => {
            let _ = stdout.write_all(text.as_bytes());
            *output_needs_newline = !text.ends_with('\n');
        }
        TestProgress::Finished { label, outcome } => {
            if *output_needs_newline {
                let _ = writeln!(stdout);
                *output_needs_newline = false;
            }
            let outcome = match outcome {
                TestOutcome::Pass => "PASS",
                TestOutcome::TestFailed => "FAIL",
                TestOutcome::PreconditionFailed => "PRECONDITION FAILED",
            };
            let _ = writeln!(stdout, "{} {} {}", task_id, label, outcome);
        }
    }

    let _ = stdout.flush();
}

fn print_result(target: &TestTarget, result: &RunResult, human: bool) {
    let target_label = target_label(target);
    let outcome = match result.status {
        TestRunStatus::Pass => "PASS",
        TestRunStatus::TestFailed => "TEST_FAILED",
        TestRunStatus::PreconditionFailed => "PRECONDITION_FAILED",
    };

    let message = result.closed_issue.as_ref().map(|issue_id| {
        format!(
            "Tests passed; corresponding issue {} was automatically closed.",
            issue_id
        )
    });

    if human {
        println!(
            "[dev-flow] {} {}: {}/{} passed",
            target_label, outcome, result.summary.passed, result.summary.total
        );
        if let Some(message) = &message {
            println!("[dev-flow] {}", message);
        }
        for failure in &result.summary.failures {
            println!("[dev-flow] {}: {}", failure.label, failure.raw_message());
        }
    } else {
        output::print_json(&TestOutput {
            target: target_label,
            outcome,
            total: result.summary.total,
            passed: result.summary.passed,
            test_failed: result.summary.test_failed,
            precondition_failed: result.summary.precondition_failed,
            failures: &result.summary.failures,
            message,
        });
    }
}
