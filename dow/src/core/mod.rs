/// dev-flow document root directory name
pub const DOC_DIR: &str = ".dev-doc";

/// Legacy document directory name (for migration detection)
pub const DOC_DIR_LEGACY: &str = "dev-doc";

pub mod agent_registry;
pub mod archive_backup;
pub mod archive_db;
pub(crate) mod changelog;
pub mod claim;
pub(crate) mod collections;
pub mod config;
pub mod doc_root;
pub mod doc_validator;
pub mod file_snapshot;
pub mod github;
pub(crate) mod input_validation;
pub(crate) mod issue;
pub mod item_id;
pub mod platform;
pub mod process;
pub mod reference_spec;
pub mod renumber;
pub mod repair_lock;
pub(crate) mod status;
pub(crate) mod task;
pub(crate) mod task_refs;
pub mod task_store;
pub(crate) mod test_adapters;
pub(crate) mod test_config;
pub(crate) mod test_execution;
pub(crate) mod test_runner;
pub mod version;
pub mod yaml;
