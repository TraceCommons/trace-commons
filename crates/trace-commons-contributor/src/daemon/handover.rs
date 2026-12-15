//! `core_handover_ready`: whether this core can stop now so another app
//! hosts it (fork, Ron 2026-12-11).
//!
//! The NEAR AI apps share one core per state directory, run in process by
//! whichever app opened first; the others attach over the socket. An
//! attached app cannot open a trace's full text (`preview-requires-embedded`),
//! so the Gateway asks for the core when it opens beside another host. The
//! host asks this method and stops its core only once stopping cuts nothing
//! off:
//!
//! - no chat reply is streaming;
//! - no temporary chat is open, since those live only in this core's memory;
//! - no coding session runs on the NEAR AI sign-in, since its proxy runs in
//!   this core.
//!
//! A periodic pass does not hold the core: a stop ends the pass after the
//! session it is reading (`watcher::tick_over`) and skips its remaining
//! steps (`pass_supervisor`), and the next core's first pass reads again.
//!
//! Read-only, and the answer is counts and a flag: nothing that names a
//! chat, a session or a person.

use super::ipc::{DaemonShared, Request, Response};

/// The method's name, as `hello` advertises it.
pub const METHOD: &str = "core_handover_ready";

/// What would be cut off if this core stopped now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holding {
    pub streaming_replies: bool,
    pub temporary_chats: usize,
    pub coding_sessions: usize,
}

impl Holding {
    pub(crate) fn read(shared: &DaemonShared) -> Self {
        let coding_sessions = shared
            .managed
            .lock()
            .ok()
            .and_then(|held| held.as_ref().ok().map(|service| service.live_route_count()))
            .unwrap_or(0);
        Self {
            streaming_replies: !shared.chat.streams.is_idle(),
            temporary_chats: shared.chat.ephemeral.len(),
            coding_sessions,
        }
    }

    pub(crate) fn is_clear(self) -> bool {
        !self.streaming_replies && self.temporary_chats == 0 && self.coding_sessions == 0
    }
}

pub(crate) fn handle(shared: &DaemonShared, req: &Request) -> Response {
    let holding = Holding::read(shared);
    Response::ok(
        req.id,
        serde_json::json!({
            "ready": holding.is_clear(),
            "streaming_replies": holding.streaming_replies,
            "temporary_chats": holding.temporary_chats,
            "coding_sessions": holding.coding_sessions,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn shared() -> (tempfile::TempDir, DaemonShared) {
        let (dir, store) = crate::config::tests_support::temp_store();
        (dir, DaemonShared::load(store).unwrap())
    }

    fn ask(shared: &DaemonShared) -> serde_json::Value {
        let req = Request {
            id: 7,
            method: METHOD.into(),
            params: serde_json::json!({}),
        };
        let reply = super::super::ipc::handle_request(shared, &req);
        assert!(reply.error.is_none(), "{:?}", reply.error);
        reply.result.unwrap()
    }

    #[test]
    fn an_idle_core_is_ready() {
        let (_dir, s) = shared();
        let answer = ask(&s);
        assert_eq!(
            answer,
            serde_json::json!({
                "ready": true,
                "streaming_replies": false,
                "temporary_chats": 0,
                "coding_sessions": 0,
            })
        );
    }

    #[test]
    fn a_streaming_reply_holds_the_core() {
        let (_dir, s) = shared();
        let stream = Uuid::new_v4();
        let _cancel = s.chat.streams.try_register(Uuid::new_v4(), stream).unwrap();
        let answer = ask(&s);
        assert_eq!(answer["ready"], false);
        assert_eq!(answer["streaming_replies"], true);

        s.chat.streams.unregister(stream);
        assert_eq!(ask(&s)["ready"], true);
    }

    #[test]
    fn a_temporary_chat_holds_the_core() {
        let (_dir, s) = shared();
        s.chat
            .ephemeral
            .create_thread("m", "near_ai", &|_| false)
            .unwrap();
        let answer = ask(&s);
        assert_eq!(answer["ready"], false);
        assert_eq!(answer["temporary_chats"], 1);
    }

    #[test]
    fn a_dry_run_core_answers_too() {
        assert!(super::super::ipc::METHODS.contains(&METHOD));
        assert!(super::super::ipc::DEV_DRY_RUN_LOCAL_METHODS.contains(&METHOD));
    }
}
