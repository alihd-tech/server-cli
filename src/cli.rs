use crate::{database_services, logs};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "serveros",
    version,
    about = "Manage Server OS VPS instances from your terminal",
    long_about = "A standalone remote management client for Server OS. It uses the authenticated control-plane API and existing server permissions."
)]
pub(crate) struct Cli {
    /// Use a named panel context instead of the active context.
    #[arg(long, global = true, value_name = "NAME", hide = true)]
    pub(crate) context: Option<String>,

    /// Advanced: select a server by ID or name for this command.
    #[arg(long, global = true, value_name = "ID_OR_NAME", hide = true)]
    pub(crate) server: Option<String>,

    /// Print machine-readable JSON instead of a human-readable view.
    #[arg(long, global = true)]
    pub(crate) json: bool,

    /// Skip interactive confirmations for mutating operations.
    #[arg(long, global = true)]
    pub(crate) yes: bool,

    /// Follow an operation until it finishes after a command queues it.
    #[arg(long, global = true)]
    pub(crate) watch: bool,

    #[command(subcommand)]
    pub(crate) command: Commands,
}

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// Connect this CLI to a Server OS panel and configure the default VPS.
    Init {
        /// Panel URL. When omitted, the wizard prompts for it.
        #[arg(long)]
        url: Option<String>,
        /// Account email. When omitted, the wizard prompts for it.
        #[arg(long)]
        email: Option<String>,
    },
    #[command(subcommand, hide = true)]
    Auth(AuthCommands),
    #[command(subcommand, hide = true)]
    Context(ContextCommands),
    #[command(subcommand, hide = true)]
    Servers(ServerCommands),
    #[command(subcommand, alias = "app")]
    Apps(AppCommands),
    #[command(subcommand, alias = "service")]
    Services(ServiceCommands),
    #[command(subcommand, alias = "job")]
    Jobs(JobCommands),
    #[command(subcommand, alias = "log")]
    Logs(LogCommands),
    #[command(subcommand, alias = "file")]
    Files(FileCommands),
    #[command(subcommand, alias = "db", hide = true)]
    Database(DatabaseCommands),
    #[command(subcommand, hide = true)]
    Diagnostics(DiagnosticsCommands),
    #[command(subcommand, hide = true)]
    Terminal(TerminalCommands),
    /// Show status for the default VPS.
    Status,
    /// Check panel connectivity, license, default VPS and host agent health.
    Doctor,
}

#[derive(Subcommand)]
pub(crate) enum AuthCommands {
    /// Sign in to the selected panel (supports authenticator MFA).
    Login {
        /// Account email. If omitted, the CLI prompts securely.
        #[arg(long)]
        email: Option<String>,
    },
    /// Verify the saved session and show the signed-in account.
    Status,
    /// Revoke the current server-side session and clear the local keyring entry.
    Logout,
}

#[derive(Subcommand)]
pub(crate) enum ContextCommands {
    /// Add a Server OS panel.
    Add {
        name: String,
        url: String,
        /// Make this the active panel context.
        #[arg(long)]
        set_default: bool,
    },
    /// List configured panel contexts.
    List,
    /// Switch the active panel context.
    Use { name: String },
    /// Show the active panel context.
    Show,
    /// Remove a panel context and its locally stored credentials.
    Remove { name: String },
}

#[derive(Subcommand)]
pub(crate) enum ServerCommands {
    /// List VPS instances available to this edition and license.
    List,
    /// Show a server's registered details.
    Show {
        /// Server ID or name. Defaults to the initialized VPS.
        target: Option<String>,
    },
    /// Set the default VPS. Choose interactively when no target is supplied.
    Use { target: Option<String> },
    /// Show the default VPS selected by initialization.
    Current,
    /// Show live health and resource status for a server.
    Status {
        /// Server ID or name. Defaults to the initialized VPS.
        target: Option<String>,
    },
    /// Show the latest host metrics snapshot.
    Metrics {
        /// Server ID or name. Defaults to the initialized VPS.
        target: Option<String>,
    },
    /// Reboot the default VPS or an explicitly selected target. Requires Pro and confirmation.
    Reboot { target: Option<String> },
    /// Shut down the default VPS or an explicitly selected target. Requires Pro and confirmation.
    Shutdown { target: Option<String> },
}

#[derive(Subcommand)]
pub(crate) enum AppCommands {
    /// List applications deployed to the selected server.
    List,
    /// Inspect an application by name or ID.
    Show { target: String },
    /// Read the latest application container logs.
    Logs {
        target: String,
        #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u16).range(1..=1000))]
        lines: u16,
    },
    /// Start an application.
    Start { target: String },
    /// Stop an application.
    Stop { target: String },
    /// Restart an application.
    Restart { target: String },
    /// Deploy an explicit application version.
    Deploy {
        target: String,
        #[arg(long)]
        version: String,
        #[arg(long, requires_all = ["migration_backup_database", "migration_backup_id"])]
        migration_backup_provider: Option<String>,
        #[arg(long, requires_all = ["migration_backup_provider", "migration_backup_id"])]
        migration_backup_database: Option<String>,
        #[arg(long, requires_all = ["migration_backup_provider", "migration_backup_database"])]
        migration_backup_id: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum ServiceCommands {
    /// List systemd services on the selected VPS.
    List,
    /// Inspect a systemd unit.
    Show { unit: String },
    /// Read recent journal logs for a systemd unit.
    Logs { unit: String },
    /// Start a systemd unit.
    Start { unit: String },
    /// Stop a systemd unit.
    Stop { unit: String },
    /// Restart a systemd unit.
    Restart { unit: String },
    /// Reload a systemd unit.
    Reload { unit: String },
}

#[derive(Subcommand)]
pub(crate) enum JobCommands {
    /// List recent operations visible to the signed-in account.
    List {
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u16).range(1..=100))]
        limit: u16,
    },
    /// Inspect an operation.
    Show { id: String },
    /// List operation events after an event ID.
    Events {
        id: String,
        #[arg(long, default_value_t = 0)]
        after: u64,
    },
    /// Follow operation events until it reaches a final state.
    Watch {
        id: String,
        #[arg(long, default_value_t = 5, hide = true, value_parser = clap::value_parser!(u8).range(1..=30))]
        interval_seconds: u8,
        /// Stop waiting after this many seconds. Zero waits indefinitely.
        #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..=86400))]
        timeout_seconds: u32,
    },
    /// Request cancellation of an operation.
    Cancel { id: String },
}

#[derive(Subcommand)]
pub(crate) enum LogCommands {
    /// List available container and journal log sources on the control-plane host.
    Sources,
    /// Query container and journal log sources on the control-plane host.
    Query {
        /// Repeat as --source container:<name> or --source journal:<unit>.
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long, value_enum, default_value = "all")]
        level: logs::LogLevel,
        #[arg(long)]
        regex: bool,
        #[arg(long, default_value_t = 200, value_parser = clap::value_parser!(u16).range(1..=5000))]
        lines: u16,
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        until: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum FileCommands {
    /// List a remote directory.
    List {
        #[arg(default_value = ".")]
        path: String,
    },
    /// Upload one local file to a remote directory.
    Upload {
        local: PathBuf,
        #[arg(long = "to", default_value = ".")]
        destination: String,
    },
    /// Download a remote file to a local path.
    Download {
        remote: String,
        local: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// Create an empty remote file.
    #[command(name = "create-file")]
    CreateFile { directory: String, name: String },
    /// Create a remote directory.
    #[command(name = "mkdir")]
    CreateFolder { directory: String, name: String },
    /// Rename a remote file or directory.
    Rename { path: String, new_name: String },
    /// Move remote files or directories to a destination.
    Move {
        #[arg(required = true, num_args = 1..=30)]
        paths: Vec<String>,
        #[arg(long = "to")]
        destination: String,
    },
    /// Copy remote files or directories to a destination.
    Copy {
        #[arg(required = true, num_args = 1..=30)]
        paths: Vec<String>,
        #[arg(long = "to")]
        destination: String,
    },
    /// Duplicate remote files or directories beside their originals.
    Duplicate {
        #[arg(required = true, num_args = 1..=30)]
        paths: Vec<String>,
    },
    /// Restore items from the remote file manager trash.
    Restore {
        #[arg(required = true, num_args = 1..=30)]
        paths: Vec<String>,
    },
    /// Move remote files or directories to trash.
    Delete {
        #[arg(required = true, num_args = 1..=30)]
        paths: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum DatabaseCommands {
    /// Inspect a database engine on the selected VPS.
    Info { engine: database_services::Engine },
    /// List databases for an engine.
    Databases { engine: database_services::Engine },
    /// List available engine backups.
    Backups { engine: database_services::Engine },
    /// List tables in a MySQL or PostgreSQL database.
    Tables {
        engine: database_services::Engine,
        #[arg(long)]
        database: String,
    },
    /// List MongoDB collections.
    Collections {
        #[arg(long)]
        database: String,
    },
    /// List Redis keys matching a pattern.
    Keys {
        #[arg(long, default_value = "*")]
        pattern: String,
        #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u16).range(1..=500))]
        limit: u16,
        #[arg(long, default_value = "0")]
        cursor: String,
    },
    /// Read one Redis key.
    GetKey { key: String },
    /// Create a MySQL or PostgreSQL database.
    CreateDatabase {
        engine: database_services::Engine,
        name: String,
        #[arg(long)]
        owner: Option<String>,
        #[arg(long)]
        charset: Option<String>,
    },
    /// Drop a MySQL database after typed confirmation and dependency checks.
    DropDatabase {
        engine: database_services::Engine,
        name: String,
    },
    /// Create a PostgreSQL schema.
    CreateSchema { database: String, schema: String },
    /// Create a MongoDB collection.
    CreateCollection {
        database: String,
        collection: String,
    },
    /// Set a Redis key with an optional TTL.
    SetKey {
        key: String,
        value: String,
        #[arg(long)]
        ttl: Option<u64>,
        #[arg(long)]
        create_only: bool,
    },
    /// Delete a Redis key after typed confirmation.
    DeleteKey { key: String },
}

#[derive(Subcommand)]
pub(crate) enum DiagnosticsCommands {
    /// Inspect remote disk usage. --refresh starts a fresh scan.
    Disk {
        #[arg(long)]
        refresh: bool,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Browse a directory in the remote disk-usage view.
    Browse {
        path: String,
        #[arg(long)]
        refresh: bool,
        #[arg(long, default_value_t = 0)]
        offset: u32,
    },
    /// Read the remote host disk metrics snapshot.
    DiskMetrics,
}

#[derive(Subcommand)]
pub(crate) enum TerminalCommands {
    /// List remote servers that support host terminal sessions.
    Targets,
    /// Open an interactive host terminal locally or on an eligible remote VPS.
    Connect { target: Option<String> },
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::{CommandFactory, Parser};

    #[test]
    fn default_help_exposes_the_daily_command_set_only() {
        let help = Cli::command().render_help().to_string();
        for command in [
            "init", "status", "doctor", "apps", "services", "files", "logs", "jobs",
        ] {
            assert!(
                help.contains(command),
                "default help should include {command}"
            );
        }
        for advanced in ["servers", "auth", "diagnostics", "terminal", "database"] {
            assert!(
                !help
                    .lines()
                    .any(|line| line.split_whitespace().next() == Some(advanced)),
                "default help should hide the {advanced} command group"
            );
        }
    }

    #[test]
    fn singular_aliases_resolve_to_the_existing_command_groups() {
        for args in [
            vec!["serveros", "app", "list"],
            vec!["serveros", "service", "list"],
            vec!["serveros", "job", "list"],
            vec!["serveros", "log", "sources"],
            vec!["serveros", "file", "list", "."],
        ] {
            assert!(Cli::try_parse_from(args).is_ok());
        }
    }

    #[test]
    fn watch_is_a_global_option_for_queued_operations() {
        assert!(Cli::try_parse_from(["serveros", "--watch", "apps", "restart", "api"]).is_ok());
        assert!(Cli::try_parse_from(["serveros", "apps", "restart", "api", "--watch"]).is_ok());
    }
}
