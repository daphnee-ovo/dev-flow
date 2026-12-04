// FrameworkTree
// cli.rs
// ├── struct Cli
// ├── enum Commands
// ├── enum TaskCommands
// ├── struct TaskListArgs
// ├── struct TaskReopenArgs
// ├── struct TaskRemoveArgs
// ├── enum IssueCommands
// ├── struct IssueListArgs
// ├── struct IssueReopenArgs
// ├── struct IssueRemoveArgs
// ├── enum ChangelogCommands
// ├── struct ChangelogAddArgs
// ├── enum BrainstormCommands
// ├── enum PrdCommands
// ├── enum SpecCommands
// ├── struct StatusArgs
// ├── enum StatusCommands
// ├── struct StatusSetArgs
// ├── struct DoctorArgs
// ├── struct InitArgs
// ├── struct IterateArgs
// ├── struct TestArgs
// ├── struct VersionArgs
// ├── struct RollbackArgs
// ├── struct ClaimArgs
// ├── struct DashboardArgs
// ├── struct SetupArgs
// ├── enum ArchiveCommands
// ├── enum InboxCommands
// └── enum HooksCommands

// dow/src/
// ├── cli.rs  -- clap subcommand and parameter definitions

use clap::{Parser, Subcommand};

pub use crate::core::reference_spec::{
    IssueCreateArgs, IssueUpdateArgs, TaskCreateArgs, TaskUpdateArgs,
};

#[derive(Parser)]
#[command(name = "dow", about = "dev-flow unified CLI dispatcher", long_about = include_str!("../references/binary/dow-help.md"), version = env!("DOW_VERSION"))]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Human-friendly output (default JSON)
    #[arg(short = 'H', long = "human", global = true)]
    pub human: bool,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Show task and issue details
    Show {
        /// Task and issue IDs; mixed IDs are supported
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,

        /// Include verbose fields such as location and compacted files
        #[arg(short = 'v', long)]
        verbose: bool,

        /// Select comma-separated fields; id and title are always included
        #[arg(long, value_delimiter = ',')]
        fields: Option<Vec<String>>,
    },

    /// Task resource management
    Task {
        #[command(subcommand)]
        command: TaskCommands,
    },

    /// Issue resource management
    Issue {
        #[command(subcommand)]
        command: IssueCommands,
    },

    /// Changelog management
    Changelog {
        #[command(subcommand)]
        command: ChangelogCommands,
    },

    /// Brainstorm document management
    Brainstorm {
        #[command(subcommand)]
        command: BrainstormCommands,
    },

    /// PRD document management
    Prd {
        #[command(subcommand)]
        command: PrdCommands,
    },

    /// SPEC document management
    Spec {
        #[command(subcommand)]
        command: SpecCommands,
    },

    /// Read/write STATUS.yaml
    Status(StatusArgs),

    /// Initialize dev-flow workflow management
    Init(InitArgs),

    /// Diagnose .dev-doc structure, spec, and consistency. With --fix, repairs
    /// run as ordered atomic steps across every branch: a failed step rolls
    /// back to the state after the last successful step and the run stops
    /// with the files to inspect and suggested manual repairs
    Doctor(DoctorArgs),

    /// Compatibility alias for `dow doctor --fix`
    Fix,

    /// Iteration delivery
    Iterate(IterateArgs),

    /// Project scan
    Scan,

    /// Run test suite
    Test(TestArgs),

    /// Internal common library
    Inbox {
        #[command(subcommand)]
        command: InboxCommands,
    },

    /// Read/write VERSION
    Version(VersionArgs),

    /// Archive query
    Archive {
        #[command(subcommand)]
        command: ArchiveCommands,
    },

    /// Hook subcommands
    Hooks {
        /// Output Codex hook protocol JSON
        #[arg(long, global = true)]
        codex_hook: bool,

        /// Output Kiro hook protocol JSON
        #[arg(long, global = true)]
        kiro_hook: bool,

        #[command(subcommand)]
        command: HooksCommands,
    },

    /// Version rollback (only rollback workflow state, does not undo git commit)
    Rollback(RollbackArgs),

    /// Declare current work associated task/issue
    Claim(ClaimArgs),

    /// Install and register to agent
    Setup(SetupArgs),

    /// Self-update binary and plugins
    Update,

    /// Installation status diagnostics
    SelfCheck,

    /// Launch web dashboard for project visualization
    Dashboard(DashboardArgs),
}

// ─── Task ────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum TaskCommands {
    /// Create task(s) — accepts flags or stdin JSON
    Create(TaskCreateArgs),
    /// Update task fields by ID
    Update(TaskUpdateArgs),
    /// Remove a pending task (with confirmation and renumbering)
    Remove(TaskRemoveArgs),
    /// List tasks (default: pending only)
    List(TaskListArgs),
    /// Print a task's prerequisite dependency tree as plain text
    Tree(TaskTreeArgs),
    /// Legacy alias for `dow show`
    Show {
        /// Task IDs
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,

        /// Include compacted file scopes
        #[arg(short = 'v', long)]
        verbose: bool,

        /// Select comma-separated fields; id and title are always included
        #[arg(long, value_delimiter = ',')]
        fields: Option<Vec<String>>,
    },
    /// Mark task(s) as done
    Done {
        ids: Vec<String>,

        /// Stream test output and show the completion result
        #[arg(short = 'v', long)]
        verbose: bool,
    },
    /// Reopen a completed task
    Reopen(TaskReopenArgs),
    /// Output task field schema
    Schema,
}

#[derive(clap::Args)]
pub struct TaskListArgs {
    /// Show all tasks including completed
    #[arg(long)]
    pub all: bool,
}

#[derive(clap::Args)]
#[command(after_help = "\
Output is plain text and does not support JSON; the global -H flag has no effect.

Markers:
  [ ]  task is pending          [x]  task is done
  ↑    this prerequisite already appears expanded above; it is not expanded again
  ⟲    this prerequisite closes a cycle; expansion stops here
  (missing)  a listed prerequisite has no matching task

Example:
  dow task tree T042 -v
  [ ] TASK-T042: Add login flow
  ├── [ ] TASK-T031: Add user table
  │   └── [ ] TASK-T012: Design schema
  └── [ ] TASK-T035: Add session store
      └── [ ] TASK-T012: Design schema ↑")]
pub struct TaskTreeArgs {
    /// Task ID whose prerequisite tree to print
    pub id: String,

    /// Show task titles alongside IDs
    #[arg(short = 'v', long)]
    pub verbose: bool,

    /// Limit expansion depth; 1 shows only direct prerequisites, 0 shows only the root
    #[arg(short = 'd', long)]
    pub depth: Option<usize>,

    /// Omit completed tasks and their subtrees, and omit completion markers
    #[arg(long)]
    pub exclude_done: bool,
}

#[derive(clap::Args)]
pub struct TaskReopenArgs {
    /// Task ID to reopen
    pub id: String,

    /// Confirmation token (TRO-xxxxxx)
    #[arg(long)]
    pub confirm: Option<String>,
}

#[derive(clap::Args)]
pub struct TaskRemoveArgs {
    /// Task ID to remove
    pub id: String,

    /// Confirmation token (TRM-xxxxxx)
    #[arg(long)]
    pub confirm: Option<String>,
}

// ─── Issue ───────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum IssueCommands {
    /// Create issue(s) — accepts flags or stdin JSON
    Create(IssueCreateArgs),
    /// Update issue fields by ID
    Update(IssueUpdateArgs),
    /// Remove an open issue (with confirmation and renumbering)
    Remove(IssueRemoveArgs),
    /// List issues (default: open only)
    List(IssueListArgs),
    /// Legacy alias for `dow show`
    Show {
        /// Issue IDs
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,

        /// Include verbose fields such as location and compacted files
        #[arg(short = 'v', long)]
        verbose: bool,

        /// Select comma-separated fields; id and title are always included
        #[arg(long, value_delimiter = ',')]
        fields: Option<Vec<String>>,
    },
    /// Close issue(s)
    Close { ids: Vec<String> },
    /// Reopen a closed issue
    Reopen(IssueReopenArgs),
    /// Output issue field schema
    Schema,
}

#[derive(clap::Args)]
pub struct IssueListArgs {
    /// Show all issues including closed
    #[arg(long)]
    pub all: bool,
}

#[derive(clap::Args)]
pub struct IssueReopenArgs {
    /// Issue ID to reopen
    pub id: String,

    /// Confirmation token (IRO-xxxxxx)
    #[arg(long)]
    pub confirm: Option<String>,
}

#[derive(clap::Args)]
pub struct IssueRemoveArgs {
    /// Issue ID to remove
    pub id: String,

    /// Confirmation token (IRM-xxxxxx)
    #[arg(long)]
    pub confirm: Option<String>,
}

// ─── Changelog ───────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ChangelogCommands {
    /// List current changelog entries
    List,
    /// Add a changelog entry
    Add(ChangelogAddArgs),
    /// Output changelog field schema
    Schema,
}

#[derive(clap::Args)]
pub struct ChangelogAddArgs {
    /// Entry text
    #[arg(long)]
    pub text: String,
}

// ─── Brainstorm ──────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum BrainstormCommands {
    /// Create BRAINSTORM.md
    Create,
    /// Output brainstorm document schema
    Schema,
}

// ─── PRD ─────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum PrdCommands {
    /// Create PRD.md
    Create,
    /// Output PRD document schema
    Schema,
}

// ─── SPEC ────────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum SpecCommands {
    /// Create SPEC.md
    Create,
    /// Output SPEC document schema
    Schema,
}

// ─── Status ──────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct StatusArgs {
    #[command(subcommand)]
    pub command: Option<StatusCommands>,

    /// Get specific field only
    #[arg(long)]
    pub field: Option<String>,
}

#[derive(Subcommand)]
pub enum StatusCommands {
    /// Set status fields
    Set(StatusSetArgs),
}

#[derive(clap::Args)]
pub struct StatusSetArgs {
    /// Set phase
    #[arg(long)]
    pub phase: Option<String>,

    /// Set mode
    #[arg(long)]
    pub mode: Option<String>,

    /// Set execution mode
    #[arg(long)]
    pub exec_mode: Option<String>,

    /// Set project name
    #[arg(long)]
    pub name: Option<String>,

    /// Set minor version goal
    #[arg(long)]
    pub goals_minor: Option<String>,

    /// Set major version goal
    #[arg(long)]
    pub goals_major: Option<String>,
}

// ─── Doctor ──────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct DoctorArgs {
    /// Auto-fix fixable issues
    #[arg(long)]
    pub fix: bool,

    /// Scan and fix every branch under .dev-doc, not just the current branch
    #[arg(long)]
    pub global: bool,

    /// With --fix: run normal fixes even though cross-version migration is
    /// pending (those still require --fix --global)
    #[arg(long)]
    pub force: bool,

    /// Show per-file auto-fix details
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

// ─── Init ────────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct InitArgs {
    /// Project name
    #[arg(long)]
    pub name: String,

    /// Development mode (full/quick/fast/mvp)
    #[arg(long, default_value = "quick")]
    pub mode: String,
}

// ─── Iterate ─────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct IterateArgs {
    /// Archive topic (required, used for archive directory naming)
    #[arg(long)]
    pub topic: String,

    /// commit type (feat/fix/refactor/docs/perf/test/style/workflow), must be explicitly specified
    #[arg(long)]
    pub r#type: String,

    /// List of files/directories to commit (space-separated)
    #[arg(long, num_args = 1..)]
    pub files: Vec<String>,

    /// bump type (default patch, create tag when explicitly specifying minor/major)
    #[arg(short = 'v', long, default_value = "patch")]
    pub bump: String,

    /// Force tag for this patch
    #[arg(long)]
    pub tag: bool,

    /// Confirmation token (ITR-xxxxxx)
    #[arg(long)]
    pub confirm: Option<String>,
}

// ─── Test ────────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct TestArgs {
    /// Run tests for a specific Task ID; omit for the full project suite
    #[arg(value_name = "TASK-ID")]
    pub task_id: Option<String>,
}

// ─── Version ─────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct VersionArgs {
    /// Manually set version number
    #[arg(long)]
    pub set: Option<String>,

    /// Bump by type (major/minor/patch)
    #[arg(long)]
    pub bump: Option<String>,
}

// ─── Rollback ────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct RollbackArgs {
    /// Target version number to rollback to
    #[arg(long)]
    pub version: Option<String>,

    /// List rollback-able versions
    #[arg(long)]
    pub list: bool,
}

// ─── Claim ───────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct ClaimArgs {
    /// ID to claim (TASK-xxx or ISSUE-xxx), show current status if not provided
    pub ids: Vec<String>,

    /// Release claim (release all if no ID provided)
    #[arg(long)]
    pub revoke: bool,

    /// Claim duration in seconds (max 1800, default 600)
    #[arg(long)]
    pub timeout: Option<u64>,

    /// Show claimed item details and remaining claim time
    #[arg(short = 'v', long)]
    pub verbose: bool,
}

// ─── Dashboard ──────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct DashboardArgs {
    /// Port to bind (default: auto-select from 9800-9900)
    #[arg(long)]
    pub port: Option<u16>,

    /// Do not open browser automatically
    #[arg(long)]
    pub no_open: bool,
}

// ─── Setup ───────────────────────────────────────────────────────────────────

#[derive(clap::Args)]
pub struct SetupArgs {
    /// Target agent (claude/codex/all)
    #[arg(long)]
    pub agent: Option<String>,
}

// ─── Archive ─────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ArchiveCommands {
    /// List all archived versions
    List {
        #[arg(long)]
        branch: Option<String>,
    },
    /// Show archive details for a version
    Show { version: String },
    /// Query archived tasks
    Tasks {
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        priority: Option<String>,
    },
    /// Query archived issues
    Issues {
        #[arg(long)]
        version: Option<String>,
        #[arg(long)]
        severity: Option<String>,
    },
    /// Output archived document raw text
    Doc {
        version: String,
        /// Document type (PRD/SPEC/TEST)
        doc_type: String,
    },
    /// Migrate from directory to SQLite
    Migrate {
        /// Delete original directories after migration
        #[arg(long)]
        delete_originals: bool,
    },
    /// Archive statistics
    Stats,
}

// ─── Inbox ───────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum InboxCommands {
    /// Generate project context summary (for agent use)
    Context,
}

// ─── Hooks ───────────────────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum HooksCommands {
    /// Inject context
    Context,

    /// Determine if file write is allowed
    Guard {
        /// File path
        file: Option<String>,
    },

    /// Post-write linkage
    PostWrite {
        /// File path (fallback: TOOL_INPUT_FILE_PATH env var)
        file: Option<String>,
    },

    /// Detect branch switch after Bash execution
    PostBash {
        /// Bash command content (fallback to TOOL_INPUT env var)
        command: Option<String>,
    },

    /// Unified session end handler (revoke claims + save changelog)
    SessionStop,
}