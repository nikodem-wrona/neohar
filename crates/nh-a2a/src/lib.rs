//! The wire of the neohar agent swarm.
//!
//! - [`types`]: the A2A v1.0 objects that neohar uses, with the proto3 JSON names of
//!   `specification/a2a.proto` (`taskId`, `TASK_STATE_WORKING`, ...).
//! - [`ext`]: the `neohar` extensions: metadata keys, URNs and error codes.
//! - [`rpc`]: the JSON-RPC 2.0 envelopes, for A2A and for the app API.
//! - [`app`]: the app API between the server and its clients (`nh` CLI, later `nh tui`).
//!
//! This crate is the only home of wire types. It has no async code.

pub mod app;
pub mod ext;
pub mod rpc;
pub mod types;

/// A new UUIDv7 as a string: the format of every id in the protocol.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The current time in RFC 3339, UTC.
pub fn now() -> String {
    jiff::Timestamp::now().to_string()
}

/// Whether an `Authorization` header carries `Bearer <token>`. The compare takes the same time
/// for every wrong token of the same length. An empty expected token matches nothing.
pub fn bearer_matches(header: Option<&str>, token: &str) -> bool {
    let Some(given) = header.and_then(|value| value.strip_prefix("Bearer ")) else {
        return false;
    };
    if token.is_empty() || given.len() != token.len() {
        return false;
    }
    given
        .bytes()
        .zip(token.bytes())
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn bearer() {
        assert!(super::bearer_matches(Some("Bearer nh_abc"), "nh_abc"));
        assert!(!super::bearer_matches(Some("Bearer nh_abd"), "nh_abc"));
        assert!(!super::bearer_matches(Some("nh_abc"), "nh_abc"));
        assert!(!super::bearer_matches(None, "nh_abc"));
        assert!(!super::bearer_matches(Some("Bearer "), ""));
    }
}
