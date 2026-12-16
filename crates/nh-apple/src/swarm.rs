//! [`Swarm`]: one connection to the server for an app, kept alive in the background.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nh_a2a::app::{AnswerTask, CreateTask, ListTasks, RetryTask, topic};
use nh_client::Client;
use tokio::sync::watch;

use crate::config::SwarmConfig;
use crate::model::{Created, Delivery, Known, NewTask, NodeCard, SwarmNode, TaskInfo, TaskList};

/// How long the swarm waits between two tries to reach the server, as `nh tui`.
const RECONNECT_EVERY: Duration = Duration::from_secs(2);

/// The most tasks that one list reads, as `nh tui`.
const TASK_LIMIT: u32 = 200;

/// The errors that the app shows.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SwarmError {
    /// No connection to the server now. The swarm tries again every 2 seconds.
    #[error("not connected to the server")]
    NotConnected,
    /// The server or the node refused the call, for example a project that the node does not
    /// have.
    #[error("{message}")]
    Refused { message: String },
    /// The connection broke during the call.
    #[error("the connection to the server broke: {message}")]
    Connection { message: String },
}

impl From<nh_client::Error> for SwarmError {
    fn from(error: nh_client::Error) -> Self {
        match error {
            nh_client::Error::Rpc(error) => Self::Refused {
                message: error.message,
            },
            other => Self::Connection {
                message: other.to_string(),
            },
        }
    }
}

/// What the app hears from the swarm. The calls come on a thread of the swarm, not on the
/// main thread.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// The swarm is connected (again). Read everything again.
    fn connected(&self, server_version: String);
    /// The connection is gone, or the try to connect failed. The swarm tries again.
    fn disconnected(&self, reason: String);
    /// Something changed: `nodes`, `tasks` or `task:<node>/<taskId>`. Read it again.
    fn changed(&self, topic: String);
}

struct Shared {
    config: SwarmConfig,
    listener: Arc<dyn Listener>,
    client: Mutex<Option<Arc<Client>>>,
    /// The topic of the open task, which a new connection subscribes to again.
    open_task: Mutex<Option<String>>,
    known: Mutex<Known>,
}

impl Shared {
    fn client(&self) -> Result<Arc<Client>, SwarmError> {
        self.client
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(SwarmError::NotConnected)
    }

    fn set_client(&self, client: Option<Arc<Client>>) {
        *self.client.lock().unwrap_or_else(PoisonError::into_inner) = client;
    }
}

/// The connection of an app to the server. It connects at once, and again after each loss,
/// until [`Swarm::stop`].
#[derive(uniffi::Object)]
pub struct Swarm {
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    handle: tokio::runtime::Handle,
    shared: Arc<Shared>,
    stop: watch::Sender<bool>,
}

#[uniffi::export]
impl Swarm {
    /// Starts the connection in the background. The listener hears each change.
    #[uniffi::constructor]
    pub fn new(config: SwarmConfig, listener: Arc<dyn Listener>) -> Result<Arc<Self>, SwarmError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("nh-swarm")
            .enable_all()
            .build()
            .map_err(|error| SwarmError::Connection {
                message: error.to_string(),
            })?;
        let shared = Arc::new(Shared {
            config,
            listener,
            client: Mutex::new(None),
            open_task: Mutex::new(None),
            known: Mutex::new(Known::default()),
        });
        let (stop, stopped) = watch::channel(false);
        let handle = runtime.handle().clone();
        handle.spawn(supervise(shared.clone(), stopped));
        Ok(Arc::new(Self {
            runtime: Mutex::new(Some(runtime)),
            handle,
            shared,
            stop,
        }))
    }

    /// The server that this swarm connects to.
    pub fn server(&self) -> String {
        self.shared.config.server.clone()
    }

    /// `true` while a connection is open.
    pub fn is_connected(&self) -> bool {
        self.shared.client().is_ok()
    }

    /// Closes the connection and stops the tries to connect.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
        self.shared.set_client(None);
    }

    /// `nodes.list`.
    pub async fn nodes(&self) -> Result<Vec<SwarmNode>, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let nodes = shared.client()?.nodes().await?;
            Ok(nodes.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// The newest tasks of every node, and an alert for each task that waits for the person
    /// or that ended since the last call. An alert of a question carries the question.
    pub async fn tasks(&self) -> Result<TaskList, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let client = shared.client()?;
            let page = client
                .tasks(&ListTasks {
                    limit: Some(TASK_LIMIT),
                    ..ListTasks::default()
                })
                .await?;
            let mut alerts = shared
                .known
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .update(&page.tasks);
            for alert in &mut alerts {
                if alert.state == crate::TaskState::InputRequired {
                    alert.question = client
                        .task(&alert.node, &alert.task_id)
                        .await?
                        .question
                        .map(Into::into);
                }
            }
            Ok(TaskList {
                tasks: page.tasks.into_iter().map(Into::into).collect(),
                alerts,
            })
        })
        .await
    }

    /// `tasks.get`. It also subscribes to the task, so that each change of it comes to the
    /// listener as `task:<node>/<taskId>`, also after a new connection.
    pub async fn task(&self, node: String, task_id: String) -> Result<TaskInfo, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let client = shared.client()?;
            let topic = topic::task(&node, &task_id);
            let new = {
                let mut open = shared
                    .open_task
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let new = open.as_deref() != Some(topic.as_str());
                *open = Some(topic.clone());
                new
            };
            if new {
                client.subscribe(vec![topic]).await?;
            }
            Ok(client.task(&node, &task_id).await?.into())
        })
        .await
    }

    /// The extended card of a node.
    pub async fn node_card(&self, node: String) -> Result<NodeCard, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move { Ok(shared.client()?.node_card(&node).await?.into()) })
            .await
    }

    /// `tasks.create`.
    pub async fn create(&self, task: NewTask) -> Result<Created, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let blank = |value: Option<String>| value.filter(|v| !v.trim().is_empty());
            let created = shared
                .client()?
                .create(&CreateTask {
                    node: task.node,
                    prompt: task.prompt,
                    project: blank(task.project),
                    harness: task.harness,
                    profile: blank(task.profile),
                    title: blank(task.title),
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            Ok(Created {
                node: created.node,
                task_id: created.task_id,
                delivery: created.delivery.into(),
            })
        })
        .await
    }

    /// `tasks.answer`. Give the text of an option, `Allow`, `Always allow` or `Deny`, or any
    /// text.
    pub async fn answer(
        &self,
        node: String,
        task_id: String,
        question_id: String,
        text: String,
    ) -> Result<Delivery, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let done = shared
                .client()?
                .answer(&AnswerTask {
                    node,
                    task_id,
                    question_id,
                    text,
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            Ok(done.delivery.into())
        })
        .await
    }

    /// `tasks.cancel`.
    pub async fn cancel(&self, node: String, task_id: String) -> Result<Delivery, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            Ok(shared
                .client()?
                .cancel(&node, &task_id)
                .await?
                .delivery
                .into())
        })
        .await
    }

    /// `tasks.retry` of a `FAILED` task. With no text the agent gets "continue".
    pub async fn retry(
        &self,
        node: String,
        task_id: String,
        text: Option<String>,
    ) -> Result<Delivery, SwarmError> {
        let shared = self.shared.clone();
        self.run(async move {
            let done = shared
                .client()?
                .retry(&RetryTask {
                    node,
                    task_id,
                    text: text.filter(|text| !text.trim().is_empty()),
                    request_id: Some(nh_a2a::new_id()),
                })
                .await?;
            Ok(done.delivery.into())
        })
        .await
    }
}

impl Swarm {
    /// Runs a call on the runtime of the swarm, so that the caller can await it from any
    /// executor (the Swift one too).
    async fn run<T: Send + 'static>(
        &self,
        call: impl Future<Output = Result<T, SwarmError>> + Send + 'static,
    ) -> Result<T, SwarmError> {
        self.handle
            .spawn(call)
            .await
            .map_err(|error| SwarmError::Connection {
                message: error.to_string(),
            })?
    }
}

impl Drop for Swarm {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        if let Some(runtime) = self
            .runtime
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            runtime.shutdown_background();
        }
    }
}

/// Connects, gives the changes to the listener until the connection closes, and connects
/// again, until `stopped` says so.
async fn supervise(shared: Arc<Shared>, mut stopped: watch::Receiver<bool>) {
    while !*stopped.borrow() {
        match connect(&shared).await {
            Ok((client, mut changes)) => {
                let version = client.welcome().server_version.clone();
                shared.set_client(Some(client));
                shared.listener.connected(version);
                loop {
                    tokio::select! {
                        change = changes.recv() => match change {
                            Some(change) => shared.listener.changed(change.topic),
                            None => break,
                        },
                        _ = stopped.changed() => break,
                    }
                }
                shared.set_client(None);
                if *stopped.borrow() {
                    return;
                }
                shared
                    .listener
                    .disconnected("The connection to the server closed.".into());
            }
            Err(error) => shared.listener.disconnected(error.to_string()),
        }
        tokio::select! {
            () = tokio::time::sleep(RECONNECT_EVERY) => {}
            _ = stopped.changed() => {}
        }
    }
}

type Changes = tokio::sync::mpsc::UnboundedReceiver<nh_a2a::app::Changed>;

async fn connect(shared: &Shared) -> Result<(Arc<Client>, Changes), SwarmError> {
    let config = &shared.config;
    if config.token.is_empty() {
        return Err(SwarmError::Refused {
            message: "No app token. Add one in the settings.".into(),
        });
    }
    let mut client = Client::connect(&config.server, &config.token, &config.app_id).await?;
    let changes = client.take_changes().ok_or(SwarmError::NotConnected)?;
    let mut topics = vec![topic::NODES.to_owned(), topic::TASKS.to_owned()];
    if let Some(open) = shared
        .open_task
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
    {
        topics.push(open);
    }
    client.subscribe(topics).await?;
    Ok((Arc::new(client), changes))
}
