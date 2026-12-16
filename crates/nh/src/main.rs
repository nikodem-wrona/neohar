//! `nh`: one binary in three roles (architecture, "Components").
//!
//! - `nh server`: the server on `pi`.
//! - `nh node`: the node on each device.
//! - `nh task ...`, `nh nodes`, `nh token new`: the CLI, the first client of the app API.
//! - `nh tui`: the terminal UI, a client of the app API too.

mod cli;
mod dirs;
mod service;
mod tailnet;
mod tui;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(name = "nh", version, about = "neohar: a personal agent swarm")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server: the registry, the replica of every task, the outbox, the app API.
    Server(ServerArgs),
    /// Run the node of this device: an A2A server that runs tasks with the harnesses.
    Node(ConfigArg),
    /// List the nodes and their state, or show the card of one node.
    Nodes(cli::NodesArgs),
    /// Send, list, show and cancel tasks.
    #[command(subcommand)]
    Task(cli::TaskCommand),
    /// Open the terminal UI: nodes, tasks, questions and new tasks on one screen.
    Tui(cli::Connection),
    /// The MCP server of the node tools for one task (the node starts it for the harness).
    Mcp(McpArgs),
    /// Start nh server or nh node with the session, and again after a crash.
    #[command(subcommand)]
    Service(service::ServiceCommand),
    /// Make tokens for server.toml, node.toml and cli.toml.
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Args)]
struct ConfigArg {
    /// The config file; default: server.toml or node.toml in the config folder of neohar.
    #[arg(long)]
    config: Option<PathBuf>,
}

#[derive(Args)]
struct ServerArgs {
    /// The config file; default: server.toml in the config folder of neohar.
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    action: Option<ServerAction>,
}

#[derive(Subcommand)]
enum ServerAction {
    /// Put a backup of the server (a server-*.db file of the backup node) in place of its
    /// database. Stop the server first. At its next start it reads the tasks from the nodes.
    Restore {
        /// The backup file.
        file: PathBuf,
        /// Replace a database that exists (it is kept as server.db.old).
        #[arg(long)]
        force: bool,
    },
}

#[derive(Args)]
struct McpArgs {
    /// The task that the tools act on; default: `NEOHAR_TASK_ID` (the harness `gemini` starts
    /// `nh mcp` from its own MCP config, with the task in the environment).
    #[arg(long)]
    task: Option<String>,
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Print a new random token.
    New,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("nh: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(cli.command)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("nh: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command) -> anyhow::Result<ExitCode> {
    match command {
        Command::Server(ServerArgs {
            config,
            action: Some(ServerAction::Restore { file, force }),
        }) => restore(config, &file, force),
        Command::Server(ServerArgs {
            config,
            action: None,
        }) => {
            init_logs();
            server(config).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Service(command) => service::service(command),
        Command::Node(arg) => {
            init_logs();
            node(arg.config).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Nodes(args) => cli::nodes(&args).await,
        Command::Task(task) => cli::task(task).await,
        Command::Tui(connection) => tui::run(&connection).await,
        Command::Mcp(args) => {
            let link = nh_node::mcp::Link {
                url: std::env::var("NEOHAR_LOCAL_URL").context("NEOHAR_LOCAL_URL is not set")?,
                token: std::env::var("NEOHAR_TASK_TOKEN")
                    .context("NEOHAR_TASK_TOKEN is not set")?,
                task_id: match args.task {
                    Some(task) => task,
                    None => std::env::var("NEOHAR_TASK_ID")
                        .context("give --task or set NEOHAR_TASK_ID")?,
                },
                tools: std::env::var("NEOHAR_TOOLS")
                    .ok()
                    .map(|list| list.split(',').map(str::to_owned).collect()),
            };
            let stdin = tokio::io::BufReader::new(tokio::io::stdin());
            nh_node::mcp::serve(link, stdin, tokio::io::stdout()).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Token(TokenCommand::New) => {
            println!("{}", new_token()?);
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Logs to stderr, through the redaction of `nh-redact`. `RUST_LOG` changes the level.
fn init_logs() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(|| nh_redact::RedactWriter::new(std::io::stderr()))
        .init();
}

/// `nh_` and 32 random bytes in hex.
fn new_token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| anyhow::anyhow!("no random bytes: {error}"))?;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("nh_{hex}"))
}

/// The database file of the server of a config.
fn server_db(config: &nh_server::ServerConfig) -> PathBuf {
    config
        .data_dir
        .clone()
        .unwrap_or_else(dirs::data)
        .join("server.db")
}

fn restore(
    config: Option<PathBuf>,
    file: &std::path::Path,
    force: bool,
) -> anyhow::Result<ExitCode> {
    let path = config.unwrap_or_else(|| dirs::config().join("server.toml"));
    let config = nh_server::ServerConfig::load(&path)?;
    let db = server_db(&config);
    let head = std::fs::read(file).with_context(|| format!("could not read {}", file.display()))?;
    if !head.starts_with(b"SQLite format 3\0") {
        anyhow::bail!("{} is not an SQLite file", file.display());
    }
    if db.exists() {
        if !force {
            anyhow::bail!("{} exists: stop the server and give --force", db.display());
        }
        std::fs::rename(&db, db.with_extension("db.old"))?;
    }
    for suffix in ["db-wal", "db-shm"] {
        let _ = std::fs::remove_file(db.with_extension(suffix));
    }
    if let Some(dir) = db.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::copy(file, &db)?;
    println!(
        "Restored {} from {}. Start the server: it reads every task again from the nodes.",
        db.display(),
        file.display()
    );
    Ok(ExitCode::SUCCESS)
}

async fn server(config: Option<PathBuf>) -> anyhow::Result<()> {
    let path = config.unwrap_or_else(|| dirs::config().join("server.toml"));
    let config = nh_server::ServerConfig::load(&path)?;
    let addr = tailnet::resolve(&config.listen)?;
    let db = server_db(&config);
    let server = nh_server::Server::open(config, &db)
        .with_context(|| format!("could not open {}", db.display()))?;
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("could not listen on {addr}"))?;
    tokio::select! {
        result = server.serve(listener) => result?,
        _ = tokio::signal::ctrl_c() => tracing::info!("server stops"),
    }
    Ok(())
}

async fn node(config: Option<PathBuf>) -> anyhow::Result<()> {
    let path = config.unwrap_or_else(|| dirs::config().join("node.toml"));
    let config = nh_node::NodeConfig::load(&path)?;
    let addr = tailnet::resolve(&config.listen)?;
    let db = config
        .data_dir
        .clone()
        .unwrap_or_else(dirs::data)
        .join("node.db");
    let node = nh_node::Node::open(config, &db)
        .await
        .with_context(|| format!("could not open {}", db.display()))?;
    if let Ok(program) = std::env::current_exe() {
        node.set_mcp_command(program);
    }
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("could not listen on {addr}"))?;
    tokio::select! {
        result = node.serve(listener) => result?,
        _ = tokio::signal::ctrl_c() => tracing::info!("node stops"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn tokens_are_new_each_time() {
        let a = super::new_token().unwrap();
        let b = super::new_token().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 3 + 64);
        assert!(a.starts_with("nh_"));
    }
}
