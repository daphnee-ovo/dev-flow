// dev-flow library entry point and CLI dispatcher
// dow/
// ├── src/
// │   ├── main.rs          -- CLI entry point
// │   ├── cli.rs           -- clap subcommand definitions
// │   ├── output.rs        -- JSON / human output toggle
// │   ├── error.rs         -- Unified error type
// │   ├── commands/        -- Subcommand implementations
// │   ├── hooks/           -- Hook subcommand implementations
// │   └── core/            -- Common library (yaml/version/git, etc.)

mod cli;
mod commands;
mod core;
mod dashboard;
mod error;
mod hooks;
mod output;

use clap::Parser;
use cli::{Cli, Commands, HooksCommands};
use std::time::Duration;

/// Wall-clock budget for a single dow invocation, including in-command waits
/// (locks, IO). Internal constant compiled into the binary, not user-visible
/// configuration; long-running commands opt out via `timeout_exempt`.
const EXECUTE_TIMEOUT: Duration = Duration::from_secs(5);

/// Parse CLI arguments, execute the selected command, and return its process exit code.
pub fn run() -> i32 {
    let cli = Cli::parse();
    let human = cli.human;

    if should_check_version(&cli.command) {
        // Async on purpose: the network check must not delay command start.
        // The reqwest client already caps it at 10s; if the command itself
        // exits earlier (timeout or completion), the thread dies with the
        // process and the cache write is simply skipped.
        std::thread::spawn(check_version_background);
    }

    match run_command(cli.command, human) {
        Ok(code) => code,
        Err(error) => {
            let exit_code = if (1..=255).contains(&error.exit_code) {
                error.exit_code
            } else {
                1
            };
            eprintln!("{}", error);
            exit_code
        }
    }
}

/// Runs the command under the wall-clock timeout. Exempt commands run inline.
/// Other commands run in `spawn_blocking`; if they do not finish within
/// `EXECUTE_TIMEOUT` the process exits with code 1. The abandoned blocking
/// task cannot be cancelled mid-flight (Rust sync code), so process-level
/// exit is the kill mechanism.
fn run_command(command: Commands, human: bool) -> Result<i32, error::DowError> {
    if timeout_exempt(&command) {
        return dispatch(command, human);
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| error::DowError::new(format!("Failed to create runtime: {}", e), 1))?;

    let outcome = rt.block_on(async move {
        let task = tokio::task::spawn_blocking(move || dispatch(command, human));
        match tokio::time::timeout(EXECUTE_TIMEOUT, task).await {
            Ok(Ok(result)) => result,
            Ok(Err(join_err)) => Err(error::DowError::new(
                format!("worker task failed: {}", join_err),
                1,
            )),
            Err(_) => Err(error::DowError::new(
                format!(
                    "execution timed out after {}s; command aborted",
                    EXECUTE_TIMEOUT.as_secs()
                ),
                1,
            )),
        }
    });

    // On timeout, skip the Runtime drop: BlockingPool::shutdown waits for the
    // abandoned blocking worker (e.g. one stuck reading stdin), which would
    // defeat the whole point of the deadline. Forgetting the runtime leaks
    // the worker by design — the process exits right after and reclaims it.
    if outcome.is_err() {
        std::mem::forget(rt);
    } else {
        drop(rt);
    }
    outcome
}

/// Commands that legitimately run longer than the default timeout: they run
/// test suites, interactive TUI, or long network transfers. Marked at the
/// code level, not user-facing configuration.
fn timeout_exempt(cmd: &Commands) -> bool {
    matches!(
        cmd,
        Commands::Task {
            command: cli::TaskCommands::Done { .. }
        }
            | Commands::Test(_)
            | Commands::Setup(_)
            | Commands::Update
            | Commands::SelfCheck
            | Commands::Dashboard(_)
            | Commands::Hooks { .. }
            // Repair steps must unwind normally rather than be killed mid-write.
            | Commands::Doctor(cli::DoctorArgs { fix: true, .. })
            | Commands::Fix
    ) || matches!(
        cmd,
        // Interactive tree browsing is a TUI session: it runs until the
        // user quits, so the wall-clock deadline must not apply. Only the
        // -i form; plain `dow task tree` is a fast read.
        Commands::Task {
            command: cli::TaskCommands::Tree(args)
        } if args.interactive
    )
}

/// Classify actual write operations, not entire resource commands. Doctor
/// acquires its own lock; dashboard mutations are checked per HTTP request.
fn command_writes_doc(command: &Commands) -> bool {
    use cli::{
        BrainstormCommands, ChangelogCommands, IssueCommands, PrdCommands, SpecCommands,
        TaskCommands,
    };
    match command {
        Commands::Task { command } => !matches!(
            command,
            TaskCommands::List(_)
                | TaskCommands::Tree(_)
                | TaskCommands::Show { .. }
                | TaskCommands::Schema
        ),
        Commands::Issue { command } => !matches!(
            command,
            IssueCommands::List(_) | IssueCommands::Show { .. } | IssueCommands::Schema
        ),
        Commands::Changelog { command } => matches!(command, ChangelogCommands::Add(_)),
        Commands::Brainstorm { command } => matches!(command, BrainstormCommands::Create),
        Commands::Prd { command } => matches!(command, PrdCommands::Create),
        Commands::Spec { command } => matches!(command, SpecCommands::Create),
        Commands::Status(args) => args.command.is_some(),
        Commands::Hooks { command, .. } => matches!(
            command,
            HooksCommands::PostWrite { .. } | HooksCommands::SessionStop
        ),
        // Test failures create issues; archive queries may initialize the DB.
        // Bare doctor also maintains directories/gitignore in its check path.
        Commands::Doctor(args) => !args.fix,
        Commands::Test(_)
        | Commands::Archive { .. }
        | Commands::Init(_)
        | Commands::Iterate(_)
        | Commands::Rollback(_)
        | Commands::Claim(_) => true,
        _ => false,
    }
}

/// Resolve the current branch doc root and check it against the repair
/// locks. Returns the blocking reason when a lock covers this branch.
fn repair_lock_check() -> Result<(), error::DowError> {
    let doc_root_path = core::doc_root::resolve_readonly(core::DOC_DIR);
    let base = core::doc_root::project_root().join(core::DOC_DIR);
    if let Some(reason) = core::repair_lock::blocked_reason(&doc_root_path, &base) {
        return Err(error::DowError::new(reason, 2));
    }
    Ok(())
}

fn dispatch(command: Commands, human: bool) -> Result<i32, error::DowError> {
    // Repair-lock pre-check: commands that write to .dev-doc start only
    // when no doctor repair holds a lock over the branch. At most two
    // lookups: the branch root, then .dev-doc/.
    if command_writes_doc(&command) {
        if let Err(error) = repair_lock_check() {
            let message = format!("[dow] {error}");
            if human {
                eprintln!("{message}");
            } else {
                let result = serde_json::json!({
                    "pass": false,
                    "errors": [message],
                    "warnings": [],
                    "ok": [],
                });
                println!("{result}");
            }
            return Ok(2);
        }
    }
    match command {
        Commands::Show {
            ids,
            verbose,
            fields,
        } => commands::show::run(ids, None, human, verbose, fields),
        Commands::Task { command } => commands::task::run(command, human),
        Commands::Issue { command } => commands::issue::run(command, human),
        Commands::Changelog { command } => commands::changelog_cmd::run(command, human),
        Commands::Brainstorm { command } => commands::brainstorm::run(command, human),
        Commands::Prd { command } => commands::prd::run(command, human),
        Commands::Spec { command } => commands::spec_cmd::run(command, human),
        Commands::Status(args) => commands::status::run(args, human),
        Commands::Init(args) => commands::init::run(args, human),
        Commands::Doctor(args) => commands::doctor::run(args, human),
        Commands::Fix => commands::doctor::run(
            cli::DoctorArgs {
                fix: true,
                global: false,
                force: false,
                verbose: false,
            },
            human,
        ),
        Commands::Iterate(args) => commands::iterate::run(args, human),
        Commands::Scan => commands::scan::run(human),
        Commands::Test(args) => commands::test_runner::run(args, human),
        Commands::Inbox { command } => match command {
            cli::InboxCommands::Context => commands::inbox::context(),
        },
        Commands::Version(args) => commands::version::run(args, human),
        Commands::Archive { command } => commands::archive::run(command, human),
        Commands::Hooks {
            codex_hook,
            kiro_hook,
            command,
        } => match command {
            HooksCommands::Context => hooks::context::run(human, codex_hook, kiro_hook),
            HooksCommands::Guard { file } => hooks::guard::run(file.unwrap_or_default(), kiro_hook),
            HooksCommands::PostWrite { file } => {
                hooks::post_write::run(file, codex_hook, kiro_hook)
            }
            HooksCommands::PostBash { command } => {
                hooks::post_bash::run(command, codex_hook, kiro_hook)
            }
            HooksCommands::SessionStop => hooks::session_stop::run(codex_hook, kiro_hook),
        },
        Commands::Rollback(args) => commands::rollback::run(args, human),
        Commands::Claim(args) => commands::claim::run(args, human),
        Commands::Setup(args) => commands::setup::run(args.agent, human),
        Commands::Update => commands::update::run(human),
        Commands::SelfCheck => commands::self_check::run(human),
        Commands::Dashboard(args) => commands::dashboard::run(args, human),
    }
}

fn should_check_version(cmd: &Commands) -> bool {
    // Setup/update/self-check/version own the version lifecycle; hooks and
    // the timing-sensitive write commands must stay latency-free.
    !matches!(
        cmd,
        Commands::Setup(_)
            | Commands::Update
            | Commands::SelfCheck
            | Commands::Hooks { .. }
            | Commands::Version(_)
            | Commands::Task {
                command: cli::TaskCommands::Create(_) | cli::TaskCommands::Update(_)
            }
            | Commands::Issue {
                command: cli::IssueCommands::Create(_) | cli::IssueCommands::Update(_)
            }
            | Commands::Claim(_)
    )
}

fn check_version_background() {
    use core::config::DowConfig;

    let mut config = DowConfig::load();
    if !version_check_cache_is_fresh(&config) {
        sync_latest_release_cache(&mut config);
    }

    let current = env!("DOW_VERSION");
    if let (Some(remote), Some(published_at)) = (
        config.latest_remote_version.as_deref(),
        config.latest_remote_published_at.as_deref(),
    ) {
        if core::github::is_update_available(current, remote, published_at) {
            eprintln!(
                "[dow] New version v{} available (current v{}), run `dow update` to upgrade",
                remote, current
            );
            if let Some(ref notes) = config.latest_release_notes {
                eprintln!("[dow] Changes: {}", notes);
            }
        }
    }
}

fn version_check_cache_is_fresh(config: &core::config::DowConfig) -> bool {
    if config.latest_remote_version.is_none() || config.latest_remote_published_at.is_none() {
        return false;
    }
    config
        .last_version_check
        .as_deref()
        .and_then(|last| chrono::DateTime::parse_from_rfc3339(last).ok())
        .map(|t| {
            let elapsed = chrono::Utc::now().signed_duration_since(t);
            elapsed.num_hours() < 24
        })
        .unwrap_or(false)
}

fn sync_latest_release_cache(config: &mut core::config::DowConfig) {
    match core::github::check_latest_version() {
        Ok(release) => {
            config.last_version_check = Some(chrono::Utc::now().to_rfc3339());
            config.latest_remote_version = Some(release.version);
            config.latest_remote_published_at = Some(release.published_at);
            config.latest_release_notes = release.notes;
        }
        Err(_) => {
            config.last_version_check = None;
            config.latest_remote_version = None;
            config.latest_remote_published_at = None;
            config.latest_release_notes = None;
        }
    }
    let _ = config.save();
}
