//! `nh tui`: one screen for the swarm in a terminal (slice 3, D11). A client of the app API like
//! the CLI: it reads the same `cli.toml`, subscribes to the nodes, the tasks and the open task,
//! and reads again what changed. When the server goes away, it tries again every 2 s.

mod app;
mod notify;
mod ui;

use std::process::ExitCode;
use std::time::Duration;

use crossterm::event::{Event, EventStream, KeyEventKind};
use futures_util::StreamExt as _;
use nh_a2a::app::{Changed, Delivery, ListTasks, topic};
use nh_client::Client;

use crate::cli::{self, Target};
use app::{Action, App};

/// How long the TUI waits between two tries to reach the server.
const RECONNECT_EVERY: Duration = Duration::from_secs(2);

/// The most tasks that the TUI reads. The filters work on these.
const TASK_LIMIT: u32 = 200;

pub async fn run(connection: &cli::Connection) -> anyhow::Result<ExitCode> {
    let target = cli::target(connection)?;
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &target).await;
    ratatui::restore();
    result.map(|()| ExitCode::SUCCESS)
}

enum Wake {
    Terminal(Option<std::io::Result<Event>>),
    Change(Option<Changed>),
    Tick,
}

async fn next_change(client: &mut Option<Client>) -> Option<Changed> {
    match client {
        Some(client) => client.next_change().await,
        None => std::future::pending().await,
    }
}

async fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    target: &Target,
) -> anyhow::Result<()> {
    let mut app = App::new(target.url.clone());
    let mut events = EventStream::new();
    let mut client: Option<Client> = None;
    let mut tick = tokio::time::interval(RECONNECT_EVERY);
    loop {
        terminal.draw(|frame| ui::draw(frame, &app))?;
        if app.quit {
            return Ok(());
        }
        let wake = tokio::select! {
            event = events.next() => Wake::Terminal(event),
            change = next_change(&mut client) => Wake::Change(change),
            _ = tick.tick(), if client.is_none() => Wake::Tick,
        };
        match wake {
            Wake::Terminal(None) => return Ok(()),
            Wake::Terminal(Some(event)) => {
                if let Event::Key(key) = event?
                    && key.kind == KeyEventKind::Press
                    && let Some(action) = app.on_key(key)
                    && let Some(current) = &client
                {
                    if let Err(error) = perform(current, &mut app, action).await {
                        lost(&mut client, &mut app, &error);
                    }
                } else if client.is_none() && app.modal.is_none() && !app.quit {
                    app.set_status("Not connected: the server does not answer.");
                }
            }
            Wake::Change(None) => {
                lost(&mut client, &mut app, &nh_client::Error::Closed);
            }
            Wake::Change(Some(changed)) => {
                if let Some(current) = &client
                    && let Err(error) = on_change(current, &mut app, &changed).await
                {
                    lost(&mut client, &mut app, &error);
                }
            }
            Wake::Tick => match connect(target, &mut app).await {
                Ok(new) => client = Some(new),
                Err(error) => app.set_status(format!("The server does not answer: {error}")),
            },
        }
    }
}

fn lost(client: &mut Option<Client>, app: &mut App, error: &dyn std::fmt::Display) {
    *client = None;
    app.connected = false;
    app.set_status(format!("Lost the server ({error}). Trying again."));
}

async fn connect(target: &Target, app: &mut App) -> anyhow::Result<Client> {
    let client = cli::connect(target).await?;
    client
        .subscribe(vec![topic::NODES.into(), topic::TASKS.into()])
        .await?;
    app.server_version = Some(client.welcome().server_version.clone());
    app.connected = true;
    reload(&client, app).await?;
    if let Some(detail) = &app.detail {
        let (node, id) = (detail.row.node.clone(), detail.row.task_id.clone());
        open(&client, app, &node, &id).await?;
    }
    app.set_status("Connected.");
    Ok(client)
}

async fn reload(client: &Client, app: &mut App) -> Result<(), nh_client::Error> {
    app.set_nodes(client.nodes().await?);
    load_tasks(client, app).await
}

async fn load_tasks(client: &Client, app: &mut App) -> Result<(), nh_client::Error> {
    let page = client
        .tasks(&ListTasks {
            limit: Some(TASK_LIMIT),
            ..ListTasks::default()
        })
        .await?;
    for alert in app.set_tasks(page.tasks) {
        notify::alert(&alert);
    }
    Ok(())
}

async fn open(
    client: &Client,
    app: &mut App,
    node: &str,
    task_id: &str,
) -> Result<(), nh_client::Error> {
    client.subscribe(vec![topic::task(node, task_id)]).await?;
    app.detail = Some(client.task(node, task_id).await?);
    Ok(())
}

async fn on_change(
    client: &Client,
    app: &mut App,
    changed: &Changed,
) -> Result<(), nh_client::Error> {
    if changed.topic == topic::NODES {
        app.set_nodes(client.nodes().await?);
    } else if changed.topic == topic::TASKS {
        load_tasks(client, app).await?;
    } else if let Some(detail) = &app.detail
        && changed.topic == topic::task(&detail.row.node, &detail.row.task_id)
    {
        app.detail = Some(client.task(&detail.row.node, &detail.row.task_id).await?);
    }
    Ok(())
}

fn delivery(delivery: Delivery, done: &str) -> String {
    match delivery {
        Delivery::Delivered => done.to_owned(),
        Delivery::Queued => {
            "Queued: the node does not answer now; the server sends it later.".into()
        }
        Delivery::AlreadyAnswered => "The question has an answer already.".into(),
        Delivery::Failed => "The node refused it.".into(),
    }
}

async fn perform(client: &Client, app: &mut App, action: Action) -> Result<(), nh_client::Error> {
    match action {
        Action::Reload => reload(client, app).await?,
        Action::Open { node, task_id } => open(client, app, &node, &task_id).await?,
        Action::OpenNode(node) => match client.node_card(&node).await {
            Ok(card) => {
                app.card = Some(card);
                app.scroll = 0;
            }
            Err(nh_client::Error::Rpc(error)) => app.set_status(error.message),
            Err(error) => return Err(error),
        },
        Action::Create(create) => match client.create(&create).await {
            Ok(created) => {
                app.set_status(delivery(created.delivery, "Sent."));
                load_tasks(client, app).await?;
                open(client, app, &created.node, &created.task_id).await?;
            }
            Err(nh_client::Error::Rpc(error)) => app.set_status(error.message),
            Err(error) => return Err(error),
        },
        Action::Answer(answer) => match client.answer(&answer).await {
            Ok(done) => app.set_status(delivery(done.delivery, "Answered.")),
            Err(nh_client::Error::Rpc(error)) => app.set_status(error.message),
            Err(error) => return Err(error),
        },
        Action::Cancel { node, task_id } => match client.cancel(&node, &task_id).await {
            Ok(done) => app.set_status(delivery(done.delivery, "Canceled.")),
            Err(nh_client::Error::Rpc(error)) => app.set_status(error.message),
            Err(error) => return Err(error),
        },
        Action::Retry(retry) => match client.retry(&retry).await {
            Ok(done) => app.set_status(delivery(done.delivery, "Retried.")),
            Err(nh_client::Error::Rpc(error)) => app.set_status(error.message),
            Err(error) => return Err(error),
        },
    }
    Ok(())
}
