//! The client of the app API for the native apps on macOS and iOS ([D10], slice 10).
//!
//! It puts [`nh_client::Client`] behind UniFFI: a [`Swarm`] object that keeps one connection
//! to the server, connects again when the server goes away, and gives each `changed`
//! notification to a [`Listener`] of the app. The records here are the shapes that the Swift
//! code shows; they come from the app API types of `nh-a2a`, which stay the only home of the
//! wire. `apps/apple/build.sh` writes the Swift bindings.
//!
//! [D10]: ../../rebuild/decisions/D10-native-apps.md

mod config;
mod model;
mod swarm;

pub use config::{SwarmConfig, load_config};
pub use model::{
    ChangedFile, Created, Delivery, HistoryLine, NewTask, NodeCard, NodeProject, SwarmNode,
    TaskAlert, TaskInfo, TaskItem, TaskList, TaskPermission, TaskQuestion, TaskState, answer_text,
};
pub use swarm::{Listener, Swarm, SwarmError};

uniffi::setup_scaffolding!();
