//! The task that owns the chats and the connection to `hermes acp`.
//!
//! One process serves every open chat: ACP names the session in each message. The process starts
//! when the first chat needs it and stops when the last chat closes. When it ends, the worker
//! starts it again after a pause and resumes each session; after [`MAX_FAILURES`] ends in
//! [`FAILURE_WINDOW`] it waits for a prompt or `hermes.retry`.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use nh_proto::api::{
    calls::hermes::HermesStart,
    common::Urgency,
    envelope::ErrorCode,
    events::{EventPayload, HermesChatEvent},
    ids::ChatId,
    model::{HermesAnswerState, HermesChatState, HermesChatValue, HermesChoice, HermesQueued},
    projections::Projection,
    time::Timestamp,
};
use nh_store::HermesChatRow;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use super::{
    conn::{Conn, Incoming, IncomingKind},
    images::Image,
    thread::{AnswerError, SourceError, Thread, duration},
};
use crate::{
    actor::ActorHandle,
    config::ConfigStore,
    error::RpcError,
    host::{Host, HostNotification},
    ids::new_ulid,
    persist::now_ms,
    projection::ProjectionHub,
};

/// The tick of the worker: renders, deadlines, the guess of the end of a turn.
const TICK: Duration = Duration::from_millis(100);
/// A turn that the core found in a resume counts as ended when the agent wrote, a usage update
/// came, and nothing happened for this long.
const SETTLE: Duration = Duration::from_secs(3);
const MAX_FAILURES: usize = 3;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);
/// The pauses before a new start, by the number of recent failures.
const BACKOFF: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(5),
    Duration::from_secs(15),
];

/// A call for the worker.
pub(crate) enum Request {
    /// The images of the first prompt come resolved.
    Start(HermesStart, Vec<Image>),
    Prompt {
        chat: ChatId,
        text: String,
        images: Vec<Image>,
        input_id: u64,
    },
    Cancel(ChatId),
    Answer {
        chat: ChatId,
        request: String,
        option: String,
    },
    Set {
        chat: ChatId,
        model: Option<String>,
        mode: Option<String>,
    },
    Retry(ChatId),
    Close(ChatId),
    /// Closes the chat, and gives its session id (or null) for `hermes sessions delete`.
    Delete(ChatId),
    Unqueue {
        chat: ChatId,
        id: String,
    },
    /// The text to copy: the session id, or the Markdown of an item.
    Copy {
        chat: ChatId,
        item: Option<String>,
    },
}

pub(crate) type Reply = oneshot::Sender<Result<Value, RpcError>>;

/// What a request of the core waits for.
enum Pending {
    Initialize,
    Open(ChatId),
    Prompt(ChatId),
    Ignore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Down,
    Initializing,
    Ready,
}

/// A prompt that waits: for the session to open, or for the end of the turn.
struct Queued {
    id: String,
    text: String,
    images: Vec<Image>,
    /// The chat already shows the prompt: it went in while the session opened.
    shown: bool,
}

struct Chat {
    id: ChatId,
    cwd: String,
    session: Option<String>,
    title: Option<String>,
    started_at: i64,
    /// The session is open on the current connection.
    open: bool,
    /// The core waits for the answer of `session/new` or `session/resume`.
    opening: bool,
    prompts: u32,
    guessed: bool,
    agent_wrote: bool,
    settle_at: Option<Instant>,
    model: Option<String>,
    models: Vec<HermesChoice>,
    mode: Option<String>,
    modes: Vec<HermesChoice>,
    context: Option<(u64, u64)>,
    error: Option<String>,
    queued: VecDeque<Queued>,
    next_queued: u64,
    /// When the turn that works started, if neohar sent its prompt.
    turn_started: Option<i64>,
    inputs: HashSet<u64>,
    /// The answers by request, to answer a request again that a new connection repeats.
    answered: HashMap<String, String>,
    thread: Thread,
}

impl Chat {
    fn new(id: ChatId, cwd: String, started_at: i64) -> Self {
        Self {
            id,
            cwd,
            session: None,
            title: None,
            started_at,
            open: false,
            opening: false,
            prompts: 0,
            guessed: false,
            agent_wrote: false,
            settle_at: None,
            model: None,
            models: Vec::new(),
            mode: None,
            modes: Vec::new(),
            context: None,
            error: None,
            queued: VecDeque::new(),
            next_queued: 0,
            turn_started: None,
            inputs: HashSet::new(),
            answered: HashMap::new(),
            thread: Thread::default(),
        }
    }

    fn state(&self, phase: Phase) -> HermesChatState {
        if !self.open {
            // An error and no attempt that runs: a prompt or `hermes.retry` tries again.
            if self.error.is_some() && !self.opening && phase != Phase::Initializing {
                return HermesChatState::Disconnected;
            }
            return HermesChatState::Starting;
        }
        if self.thread.open_approvals() > 0 {
            HermesChatState::Waiting
        } else if self.prompts > 0 || self.guessed {
            HermesChatState::Working
        } else {
            HermesChatState::Idle
        }
    }

    fn working(&self) -> bool {
        self.prompts > 0 || self.guessed
    }

    fn queue(&mut self, text: String, images: Vec<Image>, shown: bool) {
        self.next_queued += 1;
        self.queued.push_back(Queued {
            id: self.next_queued.to_string(),
            text,
            images,
            shown,
        });
    }

    /// The title that the chat shows.
    fn title(&self) -> String {
        self.title.clone().unwrap_or_else(|| folder_name(&self.cwd))
    }

    fn row(&self) -> HermesChatRow {
        HermesChatRow {
            id: self.id.to_string(),
            cwd: self.cwd.clone(),
            session: self.session.clone(),
            title: self.title.clone(),
            started_at: self.started_at,
        }
    }
}

pub(crate) struct Worker {
    hub: Arc<ProjectionHub>,
    actor: ActorHandle,
    config: Arc<ConfigStore>,
    env: Vec<(String, String)>,
    chats: BTreeMap<ChatId, Chat>,
    phase: Phase,
    conn: Option<Conn>,
    generation: u64,
    incoming: mpsc::UnboundedSender<Incoming>,
    pending: HashMap<u64, Pending>,
    failures: Vec<Instant>,
    retry_at: Option<Instant>,
    /// The process ended too often: wait for a person.
    stopped: bool,
    /// The second of the last tick, for the countdown of the deadlines.
    second: i64,
}

impl Worker {
    pub fn new(
        hub: Arc<ProjectionHub>,
        actor: ActorHandle,
        config: Arc<ConfigStore>,
        env: Vec<(String, String)>,
        incoming: mpsc::UnboundedSender<Incoming>,
    ) -> Self {
        Self {
            hub,
            actor,
            config,
            env,
            chats: BTreeMap::new(),
            phase: Phase::Down,
            conn: None,
            generation: 0,
            incoming,
            pending: HashMap::new(),
            failures: Vec::new(),
            retry_at: None,
            stopped: false,
            second: 0,
        }
    }

    /// The loop of the worker. It ends when the core drops the queue.
    pub async fn run(
        mut self,
        mut requests: mpsc::UnboundedReceiver<(Request, Reply)>,
        mut incoming: mpsc::UnboundedReceiver<Incoming>,
    ) {
        self.load().await;
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                request = requests.recv() => {
                    let Some((request, reply)) = request else { return };
                    let result = self.request(request).await;
                    let _ = reply.send(result);
                }
                Some(message) = incoming.recv() => self.incoming(message).await,
                _ = tick.tick() => self.tick().await,
            }
            self.publish();
        }
    }

    async fn load(&mut self) {
        let rows = self
            .actor
            .update(|parts| parts.store.hermes_chats())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        for row in rows {
            let Ok(id) = row.id.parse::<ChatId>() else {
                continue;
            };
            let mut chat = Chat::new(id, row.cwd, row.started_at);
            chat.session = row.session;
            chat.title = row.title;
            self.chats.insert(id, chat);
        }
        if !self.chats.is_empty() {
            self.connect().await;
        }
        self.publish_all();
    }

    // --- the calls ---------------------------------------------------------------------------

    async fn request(&mut self, request: Request) -> Result<Value, RpcError> {
        match request {
            Request::Start(start, images) => self.start(start, images).await,
            Request::Prompt {
                chat,
                text,
                images,
                input_id,
            } => self.prompt(chat, text, images, input_id).await,
            Request::Cancel(chat) => self.cancel(chat).await,
            Request::Answer {
                chat,
                request,
                option,
            } => self.answer(chat, &request, &option).await,
            Request::Set { chat, model, mode } => self.set(chat, model, mode).await,
            Request::Retry(chat) => {
                self.chat(chat)?;
                self.wake().await;
                Ok(json!({}))
            }
            Request::Close(chat) => self.close(chat).await,
            Request::Delete(chat) => {
                let session = self.chat(chat)?.session.clone();
                self.close(chat).await?;
                Ok(json!(session))
            }
            Request::Unqueue { chat, id } => {
                let chat = self.chat_mut(chat)?;
                let at = chat
                    .queued
                    .iter()
                    .position(|queued| queued.id == id && !queued.shown)
                    .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such queued prompt"))?;
                chat.queued.remove(at);
                Ok(json!({}))
            }
            Request::Copy { chat, item } => {
                let chat = self.chat(chat)?;
                let text = match item {
                    None => chat
                        .session
                        .clone()
                        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no session yet"))?,
                    Some(item) => chat.thread.source(&item).map_err(|error| match error {
                        SourceError::NoSuchItem => {
                            RpcError::new(ErrorCode::NotFound, "no such item")
                        }
                        SourceError::NoText => {
                            RpcError::invalid_params("only a prompt or an answer has text to copy")
                        }
                    })?,
                };
                Ok(Value::String(text))
            }
        }
    }

    fn chat(&self, id: ChatId) -> Result<&Chat, RpcError> {
        self.chats
            .get(&id)
            .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such chat"))
    }

    fn chat_mut(&mut self, id: ChatId) -> Result<&mut Chat, RpcError> {
        self.chats
            .get_mut(&id)
            .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such chat"))
    }

    async fn start(&mut self, start: HermesStart, images: Vec<Image>) -> Result<Value, RpcError> {
        let cwd = PathBuf::from(&start.cwd);
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Err(RpcError::invalid_params(format!(
                "{} is not the absolute path of a folder",
                start.cwd
            )));
        }
        let id = ChatId::new(new_ulid()?);
        let chat = Chat::new(id, start.cwd.clone(), now_ms());
        let row = chat.row();
        let event = EventPayload::HermesChatStarted(HermesChatEvent {
            chat: id,
            cwd: start.cwd.clone(),
        });
        self.store(row, Some(event)).await?;
        self.chats.insert(id, chat);
        let text = start.prompt.unwrap_or_default();
        if (!text.trim().is_empty() || !images.is_empty())
            && let Some(chat) = self.chats.get_mut(&id)
        {
            chat.thread.prompt(&text, hashes(&images), now_ms());
            chat.queue(text, images, true);
        }
        self.wake().await;
        if self.phase == Phase::Ready {
            self.open(id).await;
        }
        self.publish_all();
        Ok(json!({ "chat": id }))
    }

    async fn prompt(
        &mut self,
        id: ChatId,
        text: String,
        images: Vec<Image>,
        input_id: u64,
    ) -> Result<Value, RpcError> {
        if text.trim().is_empty() && images.is_empty() {
            return Err(RpcError::invalid_params("the prompt is empty"));
        }
        let chat = self.chat_mut(id)?;
        if !chat.inputs.insert(input_id) {
            return Ok(json!({}));
        }
        if chat.open {
            // The prompt waits for the end of the turn: until then it can be taken back.
            chat.queue(text, images, false);
            self.flush(id).await;
        } else {
            // A resume starts the list again, so a session that is not open shows the prompt
            // only while it waits (see `opened`). Only the first prompt shows: the others
            // wait for the end of its turn.
            let shown = chat.queued.is_empty() && (chat.session.is_none() || !chat.opening);
            if shown {
                chat.thread.prompt(&text, hashes(&images), now_ms());
            }
            chat.queue(text, images, shown);
            self.wake().await;
        }
        Ok(json!({}))
    }

    /// Sends the next prompt that waits, when the session is open and no turn works.
    async fn flush(&mut self, id: ChatId) {
        let Some(chat) = self.chats.get_mut(&id) else {
            return;
        };
        if !chat.open || chat.working() {
            return;
        }
        let Some(next) = chat.queued.pop_front() else {
            return;
        };
        if !next.shown {
            chat.thread
                .prompt(&next.text, hashes(&next.images), now_ms());
        }
        self.send_prompt(id, next.text, &next.images).await;
    }

    async fn send_prompt(&mut self, id: ChatId, text: String, images: &[Image]) {
        let Some(session) = self.chats.get(&id).and_then(|c| c.session.clone()) else {
            return;
        };
        let mut prompt = Vec::with_capacity(images.len() + 1);
        if !text.trim().is_empty() {
            prompt.push(json!({"type": "text", "text": text}));
        }
        prompt.extend(images.iter().map(Image::block));
        let params = json!({
            "sessionId": session,
            "prompt": prompt,
        });
        match self.send_request("session/prompt", params).await {
            Some(rpc) => {
                self.pending.insert(rpc, Pending::Prompt(id));
                if let Some(chat) = self.chats.get_mut(&id) {
                    if chat.prompts == 0 {
                        chat.turn_started = Some(now_ms());
                    }
                    chat.prompts += 1;
                    chat.thread.touch_last();
                }
            }
            None => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.thread
                        .notice("The prompt did not reach Hermes.", now_ms());
                }
            }
        }
    }

    async fn cancel(&mut self, id: ChatId) -> Result<Value, RpcError> {
        let chat = self.chat_mut(id)?;
        let session = chat.session.clone();
        let ids = chat.thread.end_approvals(HermesAnswerState::Gone);
        chat.guessed = false;
        if let (Some(session), Some(conn)) = (session, self.conn.as_mut()) {
            for rpc in ids {
                let _ = conn
                    .respond(rpc, json!({"outcome": {"outcome": "cancelled"}}))
                    .await;
            }
            let _ = conn
                .notify("session/cancel", json!({"sessionId": session}))
                .await;
        }
        Ok(json!({}))
    }

    async fn answer(&mut self, id: ChatId, request: &str, option: &str) -> Result<Value, RpcError> {
        let chat = self.chat_mut(id)?;
        let (rpc, option) = chat
            .thread
            .answer(request, option)
            .map_err(|error| match error {
                AnswerError::NoSuchRequest => {
                    RpcError::new(ErrorCode::NotFound, "no such approval")
                }
                AnswerError::NoSuchOption => RpcError::invalid_params("no such option"),
                AnswerError::NotOpen(HermesAnswerState::Expired) => RpcError::new(
                    ErrorCode::Conflict,
                    "the deadline went by, and Hermes denied the request",
                ),
                AnswerError::NotOpen(_) => {
                    RpcError::new(ErrorCode::Conflict, "the approval is not open")
                }
            })?;
        chat.answered.insert(request.to_owned(), option.clone());
        if let Some(conn) = self.conn.as_mut() {
            let result = json!({"outcome": {"outcome": "selected", "optionId": option}});
            if let Err(error) = conn.respond(rpc, result).await {
                tracing::warn!(%error, "an answer did not reach hermes acp");
            }
        }
        Ok(json!({}))
    }

    async fn set(
        &mut self,
        id: ChatId,
        model: Option<String>,
        mode: Option<String>,
    ) -> Result<Value, RpcError> {
        let chat = self.chat(id)?;
        let session = chat
            .session
            .clone()
            .filter(|_| chat.open)
            .ok_or_else(|| RpcError::new(ErrorCode::Conflict, "the chat is not open yet"))?;
        if let Some(model) = &model
            && !chat.models.iter().any(|m| m.id == *model)
        {
            return Err(RpcError::invalid_params("no such model"));
        }
        if let Some(mode) = &mode
            && !chat.modes.iter().any(|m| m.id == *mode)
        {
            return Err(RpcError::invalid_params("no such mode"));
        }
        if let Some(model) = model {
            let params = json!({"sessionId": session, "modelId": model});
            if let Some(rpc) = self.send_request("session/set_model", params).await {
                self.pending.insert(rpc, Pending::Ignore);
            }
            if let Some(chat) = self.chats.get_mut(&id) {
                chat.model = Some(model);
            }
        }
        if let Some(mode) = mode {
            let params = json!({"sessionId": session, "modeId": mode});
            if let Some(rpc) = self.send_request("session/set_mode", params).await {
                self.pending.insert(rpc, Pending::Ignore);
            }
            if let Some(chat) = self.chats.get_mut(&id) {
                chat.mode = Some(mode);
            }
        }
        Ok(json!({}))
    }

    async fn close(&mut self, id: ChatId) -> Result<Value, RpcError> {
        let cwd = self.chat(id)?.cwd.clone();
        if self.chat(id)?.working() {
            let _ = self.cancel(id).await;
        }
        let row_id = id.to_string();
        let event = EventPayload::HermesChatClosed(HermesChatEvent { chat: id, cwd });
        self.actor
            .update(move |mut parts| {
                parts.commit(|tx| {
                    tx.delete_hermes_chat(&row_id)?;
                    tx.append(Some(&row_id), &event)?;
                    Ok(())
                })
            })
            .await
            .map_err(|e| RpcError::internal(e.to_string()))?
            .map_err(|e| RpcError::internal(e.to_string()))?;
        if let Some(chat) = self.chats.remove(&id) {
            for entry in chat.thread.entries() {
                self.hub.remove(Projection::HermesChat(id), &entry.key);
            }
        }
        self.hub.remove(Projection::HermesChats, &id.to_string());
        if self.chats.is_empty() {
            self.disconnect();
        }
        self.publish_order();
        Ok(json!({}))
    }

    async fn store(&self, row: HermesChatRow, event: Option<EventPayload>) -> Result<(), RpcError> {
        let subject = row.id.clone();
        self.actor
            .update(move |mut parts| {
                parts.commit(|tx| {
                    tx.put_hermes_chat(&row)?;
                    if let Some(event) = &event {
                        tx.append(Some(&subject), event)?;
                    }
                    Ok(())
                })
            })
            .await
            .map_err(|e| RpcError::internal(e.to_string()))?
            .map_err(|e| RpcError::internal(e.to_string()))
    }

    async fn store_detached(&self, id: ChatId) {
        if let Some(chat) = self.chats.get(&id)
            && let Err(error) = self.store(chat.row(), None).await
        {
            tracing::warn!(%error, "a chat with hermes is not stored");
        }
    }

    // --- the connection ---------------------------------------------------------------------

    /// Starts the process if a chat needs it, or opens the sessions that are not open.
    async fn wake(&mut self) {
        self.stopped = false;
        self.retry_at = None;
        match self.phase {
            Phase::Down if !self.chats.is_empty() => self.connect().await,
            Phase::Ready => {
                let ids: Vec<ChatId> = self.chats.keys().copied().collect();
                for id in ids {
                    self.open(id).await;
                }
            }
            _ => {}
        }
    }

    async fn connect(&mut self) {
        let config = self.config.config();
        let hermes = &config.hermes;
        self.generation += 1;
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        let spawned = Conn::spawn(
            &hermes.command,
            &hermes.args,
            &self.env,
            &home,
            self.generation,
            self.incoming.clone(),
        );
        let mut conn = match spawned {
            Ok(conn) => conn,
            Err(error) => {
                let text = format!("{} does not start: {error}", hermes.command);
                self.failed(text);
                return;
            }
        };
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
            },
            "clientInfo": {"name": "neohar", "version": env!("CARGO_PKG_VERSION")},
        });
        match conn.request("initialize", params).await {
            Ok(rpc) => {
                self.pending.insert(rpc, Pending::Initialize);
                self.conn = Some(conn);
                self.phase = Phase::Initializing;
            }
            Err(error) => self.failed(format!("hermes acp does not answer: {error}")),
        }
    }

    fn disconnect(&mut self) {
        // The reader of the old process must not stop the next one.
        self.generation += 1;
        self.conn = None;
        self.phase = Phase::Down;
        self.pending.clear();
        for chat in self.chats.values_mut() {
            chat.open = false;
            chat.opening = false;
        }
    }

    /// The process ended or did not start.
    fn failed(&mut self, error: String) {
        self.disconnect();
        let now = Instant::now();
        self.failures
            .retain(|at| now.duration_since(*at) < FAILURE_WINDOW);
        self.failures.push(now);
        let count = self.failures.len();
        if count > MAX_FAILURES {
            self.stopped = true;
            self.retry_at = None;
        } else {
            self.retry_at = Some(now + BACKOFF[(count - 1).min(BACKOFF.len() - 1)]);
        }
        let at = now_ms();
        for chat in self.chats.values_mut() {
            let lost = chat.prompts > 0;
            chat.prompts = 0;
            chat.turn_started = None;
            chat.guessed = false;
            chat.thread.end_approvals(HermesAnswerState::Gone);
            if lost {
                chat.thread.notice(
                    "hermes acp stopped during the turn. The gateway of Hermes can still run it; \
                     the chat shows it when the session comes back.",
                    at,
                );
            }
            chat.error = Some(error.clone());
        }
    }

    async fn send_request(&mut self, method: &str, params: Value) -> Option<u64> {
        let conn = self.conn.as_mut()?;
        match conn.request(method, params).await {
            Ok(rpc) => Some(rpc),
            Err(error) => {
                tracing::warn!(%error, method, "a request did not reach hermes acp");
                None
            }
        }
    }

    /// Opens the session of a chat on the connection: new or resumed.
    async fn open(&mut self, id: ChatId) {
        let Some(chat) = self.chats.get_mut(&id) else {
            return;
        };
        if chat.open || chat.opening {
            return;
        }
        chat.opening = true;
        let (method, params) = match &chat.session {
            Some(session) => {
                // The resume sends the history again, before its answer.
                chat.thread.reset();
                (
                    "session/resume",
                    json!({"sessionId": session, "cwd": chat.cwd, "mcpServers": []}),
                )
            }
            None => ("session/new", json!({"cwd": chat.cwd, "mcpServers": []})),
        };
        match self.send_request(method, params).await {
            Some(rpc) => {
                self.pending.insert(rpc, Pending::Open(id));
            }
            None => {
                if let Some(chat) = self.chats.get_mut(&id) {
                    chat.opening = false;
                }
            }
        }
    }

    async fn incoming(&mut self, message: Incoming) {
        if message.generation != self.generation {
            return;
        }
        match message.kind {
            IncomingKind::Closed(last) => {
                let text = if last.is_empty() {
                    "hermes acp stopped".to_owned()
                } else {
                    format!("hermes acp stopped: {last}")
                };
                self.failed(text);
            }
            IncomingKind::Message(message) => {
                let method = message.get("method").and_then(Value::as_str);
                let id = message.get("id").cloned();
                match (method, id) {
                    (Some(method), Some(id)) => {
                        let method = method.to_owned();
                        self.agent_request(&method, id, &message).await;
                    }
                    (Some("session/update"), None) => self.update(&message),
                    (Some(_), None) => {}
                    (None, Some(id)) => self.response(&id, &message).await,
                    (None, None) => {}
                }
            }
        }
    }

    fn session_chat(&mut self, params: &Value) -> Option<&mut Chat> {
        let session = params.get("sessionId").and_then(Value::as_str)?;
        self.chats
            .values_mut()
            .find(|chat| chat.session.as_deref() == Some(session))
    }

    fn update(&mut self, message: &Value) {
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(update) = params.get("update") else {
            return;
        };
        let Some(chat) = self.session_chat(&params) else {
            return;
        };
        let outcome = chat.thread.update(update, now_ms());
        if let Some((used, size)) = outcome.context {
            chat.context = Some((used, size));
        }
        if let Some(mode) = outcome.mode {
            chat.mode = Some(mode);
        }
        if chat.guessed {
            if outcome.agent_text {
                chat.agent_wrote = true;
            }
            if outcome.tool {
                chat.agent_wrote = false;
                chat.settle_at = None;
            } else if outcome.usage && chat.agent_wrote {
                chat.settle_at = Some(Instant::now() + SETTLE);
            } else if outcome.agent_text {
                chat.settle_at = None;
            }
        }
        if let Some(title) = outcome.title
            && chat.title.as_deref() != Some(title.as_str())
        {
            chat.title = Some(title);
            let id = chat.id;
            let row = chat.row();
            let actor = self.actor.clone();
            tokio::spawn(async move {
                let stored = actor
                    .update(move |mut parts| parts.commit(|tx| tx.put_hermes_chat(&row)))
                    .await;
                if !matches!(stored, Ok(Ok(()))) {
                    tracing::warn!(chat = %id, "the title of a chat is not stored");
                }
            });
        }
    }

    async fn agent_request(&mut self, method: &str, rpc: Value, message: &Value) {
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        if method != "session/request_permission" {
            if let Some(conn) = self.conn.as_mut() {
                let _ = conn
                    .respond_error(rpc, -32601, &format!("neohar does not support {method}"))
                    .await;
            }
            return;
        }
        let timeout = i64::from(self.config.config().hermes.approval_timeout_s) * 1000;
        let now = now_ms();
        let Some(chat) = self.session_chat(&params) else {
            if let Some(conn) = self.conn.as_mut() {
                let _ = conn
                    .respond(rpc, json!({"outcome": {"outcome": "cancelled"}}))
                    .await;
            }
            return;
        };
        let open_before = chat.thread.first_open_approval();
        let request = chat.thread.approval(rpc, &params, now, now + timeout);
        // A request that a new connection repeats, after an answer of the person.
        if let Some(option) = chat.answered.get(&request).cloned()
            && let Ok((rpc, option)) = chat.thread.answer(&request, &option)
        {
            if let Some(conn) = self.conn.as_mut() {
                let _ = conn
                    .respond(
                        rpc,
                        json!({"outcome": {"outcome": "selected", "optionId": option}}),
                    )
                    .await;
            }
            return;
        }
        // A request that a new connection repeats while it is open notified already.
        if open_before.as_deref() != Some(request.as_str()) {
            let title = params
                .get("toolCall")
                .and_then(|call| call.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("Hermes asks for an approval.")
                .to_owned();
            let chat_title = chat.title();
            self.notify(&chat_title, title, Urgency::High, false);
        }
    }

    /// Shows a notification when no window of a desktop client has the focus. The setting
    /// `agents.turn_end_notice` turns off the one of a turn end.
    fn notify(&self, chat_title: &str, body: String, urgency: Urgency, turn_end: bool) {
        if turn_end && !self.config.config().agents.turn_end_notice {
            return;
        }
        let notification = HostNotification {
            title: format!("Hermes: {chat_title}"),
            body,
            urgency,
            interaction: None,
            pane: None,
            actions: Vec::new(),
        };
        let actor = self.actor.clone();
        tokio::spawn(async move {
            let _ = actor
                .update(move |parts| {
                    if parts.state.focus.desk_focused() {
                        return;
                    }
                    if let Some(host) = parts.state.host.as_ref() {
                        host.notify(notification);
                    }
                })
                .await;
        });
    }

    async fn response(&mut self, id: &Value, message: &Value) {
        let Some(pending) = id.as_u64().and_then(|id| self.pending.remove(&id)) else {
            return;
        };
        let error = message
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let result = message.get("result").cloned().unwrap_or(Value::Null);
        match pending {
            Pending::Ignore => {}
            Pending::Initialize => {
                if let Some(error) = error {
                    self.failed(format!("hermes acp refused to start: {error}"));
                    return;
                }
                self.phase = Phase::Ready;
                self.failures.clear();
                let ids: Vec<ChatId> = self.chats.keys().copied().collect();
                for id in ids {
                    self.open(id).await;
                }
            }
            Pending::Open(id) => self.opened(id, error, &result).await,
            Pending::Prompt(id) => {
                let Some(chat) = self.chats.get_mut(&id) else {
                    return;
                };
                chat.prompts = chat.prompts.saturating_sub(1);
                chat.guessed = false;
                chat.settle_at = None;
                let started = chat.turn_started.take();
                let at = now_ms();
                let mut ended = false;
                if let Some(error) = error {
                    chat.thread.notice(&format!("Hermes: {error}"), at);
                } else if result.get("stopReason").and_then(Value::as_str) == Some("cancelled") {
                    chat.thread.notice("The turn was stopped.", at);
                } else {
                    if let Some(started) = started {
                        let text = format!("Worked for {}", duration(at - started));
                        chat.thread.turn_end(&text, at);
                    }
                    ended = true;
                }
                if chat.prompts == 0 {
                    chat.thread.end_turn();
                } else {
                    chat.turn_started = Some(at);
                }
                if ended {
                    let chat_title = chat.title();
                    self.notify(
                        &chat_title,
                        "The turn ended.".to_owned(),
                        Urgency::Low,
                        true,
                    );
                }
                self.flush(id).await;
            }
        }
    }

    async fn opened(&mut self, id: ChatId, error: Option<String>, result: &Value) {
        let Some(chat) = self.chats.get_mut(&id) else {
            return;
        };
        chat.opening = false;
        if let Some(error) = error {
            chat.error = Some(format!("Hermes did not open the session: {error}"));
            chat.thread.notice(
                chat.error
                    .as_deref()
                    .unwrap_or("Hermes did not open the session"),
                now_ms(),
            );
            return;
        }
        let new_session = result
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let resumed = chat.session.is_some();
        if let Some(session) = new_session {
            chat.session = Some(session);
        }
        chat.open = true;
        chat.error = None;
        if let Some(models) = result.get("models") {
            chat.models = choices(models.get("availableModels"), "modelId");
            chat.model = models
                .get("currentModelId")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        if let Some(modes) = result.get("modes") {
            chat.modes = choices(modes.get("availableModes"), "id");
            chat.mode = modes
                .get("currentModeId")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        if resumed && chat.prompts == 0 && chat.thread.ends_open() {
            chat.guessed = true;
            chat.agent_wrote = false;
        }
        if resumed {
            // The resume started the list again: the prompt that shows comes after the history.
            let at = now_ms();
            for queued in chat.queued.iter().filter(|queued| queued.shown) {
                chat.thread.prompt(&queued.text, hashes(&queued.images), at);
            }
        } else {
            self.store_detached(id).await;
        }
        // The first prompt goes; the others wait for the end of its turn.
        self.flush(id).await;
    }

    async fn tick(&mut self) {
        let now = Instant::now();
        let at = now_ms();
        let second = at / 1000;
        let new_second = second != self.second;
        self.second = second;
        let mut settled = Vec::new();
        for chat in self.chats.values_mut() {
            chat.thread.expire(at);
            if new_second {
                chat.thread.touch_open_approvals();
            }
            if chat.guessed && chat.settle_at.is_some_and(|settle| settle <= now) {
                chat.guessed = false;
                chat.settle_at = None;
                chat.thread.end_turn();
                settled.push(chat.id);
            }
        }
        for id in settled {
            self.flush(id).await;
        }
        if !self.stopped
            && !self.chats.is_empty()
            && self.phase == Phase::Down
            && self.retry_at.is_some_and(|retry| retry <= now)
        {
            self.retry_at = None;
            self.connect().await;
        }
    }

    // --- the projections ---------------------------------------------------------------------

    fn value(&self, chat: &Chat) -> HermesChatValue {
        let now = now_ms();
        let files = chat.thread.files(&chat.cwd);
        let turn_text = if chat.prompts > 0 {
            Some(chat.turn_started.map_or_else(
                || "Working".to_owned(),
                |started| format!("Working for {}", duration(now - started)),
            ))
        } else {
            chat.guessed.then(|| "Working".to_owned())
        };
        HermesChatValue {
            id: chat.id,
            title: chat.title(),
            cwd: chat.cwd.clone(),
            session: chat.session.clone(),
            state: chat.state(self.phase),
            guessed: chat.guessed,
            model: chat.model.clone(),
            models: chat.models.clone(),
            mode: chat.mode.clone(),
            modes: chat.modes.clone(),
            context_text: chat
                .context
                .map(|(used, size)| format!("{} of {} tokens", kilo(used), kilo(size))),
            pending: chat.thread.open_approvals(),
            approval: chat.thread.first_open_approval(),
            context_percent: chat.context.map(|(used, size)| {
                u8::try_from((used.saturating_mul(100) / size.max(1)).min(100)).unwrap_or(100)
            }),
            turn_text,
            queued: chat
                .queued
                .iter()
                .filter(|queued| !queued.shown)
                .map(|queued| HermesQueued {
                    id: queued.id.clone(),
                    text: queued.text.clone(),
                    images: hashes(&queued.images),
                })
                .collect(),
            files_text: match files.len() {
                0 => None,
                1 => Some("1 file changed".to_owned()),
                n => Some(format!("{n} files changed")),
            },
            files,
            folder: folder_name(&chat.cwd),
            error: if self.stopped {
                chat.error
                    .as_ref()
                    .map(|e| format!("{e}. neohar stopped trying; send a prompt or retry."))
            } else {
                chat.error.clone()
            },
            started_at: Timestamp(chat.started_at),
            time_text: crate::git_view::ago(now, chat.started_at),
        }
    }

    fn publish_all(&mut self) {
        let ids: Vec<ChatId> = self.chats.keys().copied().collect();
        for id in ids {
            self.publish_chat(id);
        }
        self.publish_order();
    }

    fn publish_chat(&self, id: ChatId) {
        let Some(chat) = self.chats.get(&id) else {
            return;
        };
        if let Ok(json) = serde_json::to_value(self.value(chat)) {
            self.hub.set(Projection::HermesChats, &id.to_string(), json);
        }
    }

    fn publish_order(&self) {
        let newest: Vec<&Chat> = self.chats.values().rev().collect();
        self.hub
            .set_order(Projection::HermesChats, &chat_order(&newest));
    }

    /// Publishes what changed. The hub compares the values, so a row that did not change makes
    /// no patch.
    fn publish(&mut self) {
        let ids: Vec<ChatId> = self.chats.keys().copied().collect();
        for id in ids {
            self.publish_chat(id);
            let Some(chat) = self.chats.get_mut(&id) else {
                continue;
            };
            if !chat.thread.has_changes() {
                continue;
            }
            let working = chat.working();
            let changes = chat.thread.take_changes(working, now_ms());
            let projection = Projection::HermesChat(id);
            for key in &changes.removed {
                self.hub.remove(projection, key);
            }
            for item in changes.items {
                if let Ok(json) = serde_json::to_value(&item) {
                    self.hub.set(projection, &item.id, json);
                }
            }
            if let Some(order) = changes.order {
                self.hub.set_order(projection, &order);
            }
        }
    }
}

/// The keys of the chats, newest first, with the chats of one folder together. The folder of
/// the newest chat comes first.
fn chat_order(newest: &[&Chat]) -> Vec<String> {
    let mut folders: Vec<&str> = Vec::new();
    for chat in newest {
        if !folders.contains(&chat.cwd.as_str()) {
            folders.push(&chat.cwd);
        }
    }
    folders
        .iter()
        .flat_map(|folder| {
            newest
                .iter()
                .filter(move |chat| chat.cwd == *folder)
                .map(|chat| chat.id.to_string())
        })
        .collect()
}

/// The choices of a session. Hermes names a model "provider · model": the provider is its
/// group and the model its short name. The choices of one group come together, in the order
/// of their first choice.
pub(super) fn choices(list: Option<&Value>, id_key: &str) -> Vec<HermesChoice> {
    let all: Vec<HermesChoice> = list
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|choice| {
                    let id = choice.get(id_key)?.as_str()?.to_owned();
                    let name = choice
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&id)
                        .to_owned();
                    let (group, short) = match name.split_once(" · ") {
                        Some((group, short)) if !group.is_empty() && !short.is_empty() => {
                            (Some(group.to_owned()), Some(short.to_owned()))
                        }
                        _ => (None, None),
                    };
                    Some(HermesChoice {
                        id,
                        name,
                        short,
                        group,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut groups: Vec<Option<String>> = Vec::new();
    for choice in &all {
        if !groups.contains(&choice.group) {
            groups.push(choice.group.clone());
        }
    }
    groups
        .iter()
        .flat_map(|group| all.iter().filter(move |choice| choice.group == *group))
        .cloned()
        .collect()
}

/// The blob hashes of images, for the items and the queue.
fn hashes(images: &[Image]) -> Vec<String> {
    images.iter().map(|image| image.hash.clone()).collect()
}

fn folder_name(cwd: &str) -> String {
    std::path::Path::new(cwd)
        .file_name()
        .map_or_else(|| cwd.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// 15234 → "15k".
fn kilo(tokens: u64) -> String {
    if tokens >= 1000 {
        format!("{}k", tokens / 1000)
    } else {
        tokens.to_string()
    }
}
