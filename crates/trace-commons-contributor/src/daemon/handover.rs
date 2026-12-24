//! `core_handover_ready`: whether this core can stop now so another app
//! hosts it (Ron, 2026-12-11).
//!
//! The NEAR AI apps share one core per state directory, run in process by
//! whichever app opened first; the others attach over the socket. An
//! attached app cannot open a trace's full text (`preview-requires-embedded`),
//! so the Gateway asks for the core when it opens beside another host. The
//! host asks this method and stops its core only once stopping cuts nothing
//! off:
//!
//! - no chat send is in preflight and no reply is streaming;
//! - no temporary chat is open, since those live only in this core's memory;
//! - no coding session runs on the NEAR AI sign-in, since its proxy runs in
//!   this core;
//! - no sign-in is waiting on a browser: the page answers to this process, and
//!   the next core knows nothing of it.
//!
//! A periodic pass does not hold the core: a stop ends the pass after the
//! session it is reading (`watcher::tick_over`) and skips its remaining
//! steps (`pass_supervisor`), and the next core's first pass reads again.
//!
//! The socket query is read-only. A host ending its own process can also
//! reserve the gap between the last check and teardown via handle_local.
//! The answer never names a chat, a session or a person.

use super::ipc::{DaemonShared, Request, Response};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// The method's name, as `hello` advertises it.
pub const METHOD: &str = "core_handover_ready";

/// Serialize admitting work with the host's final check. A send has no
/// stream slot during model and balance checks. Counting it as a stream
/// there would wrongly prevent the first send from selecting its route.
#[derive(Default)]
pub(crate) struct Admission(Mutex<Starting>);

#[derive(Default)]
struct Starting {
    chat: usize,
    login: usize,
    // The outer Windows shutdown deadline is 30 seconds. Never strand a
    // live core on a lost cancellation or a failed teardown.
    stopping: Option<(Uuid, Instant)>,
}

pub(crate) struct StartGuard<'a> {
    admission: &'a Admission,
    chat: bool,
}

impl Admission {
    pub(crate) fn begin(&self, req: &Request) -> Result<Option<StartGuard<'_>>, ()> {
        let chat = match req.method.as_str() {
            "chat_send_message" | "chat_create_thread" => true,
            "account_sign_in" | "near_account_start" | "near_ai_credential_start" => false,
            "account_login_change" if req.params["step"] != "status" => false,
            _ => return Ok(None),
        };
        let mut state = self.0.lock().expect("handover");
        if state
            .stopping
            .is_some_and(|(_, until)| until > Instant::now())
        {
            return Err(());
        }
        if chat {
            state.chat += 1;
        } else {
            state.login += 1;
        }
        Ok(Some(StartGuard {
            admission: self,
            chat,
        }))
    }
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.admission.0.lock().expect("handover");
        if self.chat {
            state.chat -= 1;
        } else {
            state.login -= 1;
        }
    }
}

/// What would be cut off if this core stopped now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holding {
    pub streaming_replies: bool,
    pub temporary_chats: usize,
    pub coding_sessions: usize,
    pub sign_ins: usize,
}

impl Holding {
    fn read(shared: &DaemonShared, starting: &Starting) -> Self {
        let coding_sessions = shared
            .managed
            .lock()
            .ok()
            .and_then(|held| held.as_ref().ok().map(|service| service.live_route_count()))
            .unwrap_or(0);
        let dir = shared.store.dir();
        let sign_ins = [
            super::nearai_credential::ceremony::in_progress(dir),
            super::account_onboarding::in_progress(dir),
            super::native_identity::sign_in_waiting(dir),
            super::account_login_change::in_progress(dir),
        ];
        Self {
            streaming_replies: starting.chat > 0 || !shared.chat.streams.is_idle(),
            temporary_chats: shared.chat.ephemeral.len(),
            coding_sessions,
            sign_ins: sign_ins
                .into_iter()
                .filter(|waiting| *waiting)
                .count()
                .max(starting.login),
        }
    }

    pub(crate) fn is_clear(self) -> bool {
        !self.streaming_replies
            && self.temporary_chats == 0
            && self.coding_sessions == 0
            && self.sign_ins == 0
    }
}

pub(crate) fn handle(shared: &DaemonShared, req: &Request) -> Response {
    let state = shared.handover.0.lock().expect("handover");
    answer(req, Holding::read(shared, &state))
}

/// Embedded-only extension. An old or cancelled quit cannot release the
/// reservation of a later one. A normal probe never blocks new work.
pub(super) fn host_request(shared: &DaemonShared, req: &Request) -> Response {
    let token = |name: &str| req.params.get(name)?.as_str()?.parse::<Uuid>().ok();
    let mut state = shared.handover.0.lock().expect("handover");
    let holding = Holding::read(shared, &state);
    if let Some(id) = token("cancel_quit") {
        if state.stopping.is_some_and(|(owner, _)| owner == id) {
            state.stopping = None;
        }
    } else if let Some(id) = token("reserve_quit") {
        // Coding sessions alone do not hold a confirmed quit.
        if !holding.streaming_replies && holding.temporary_chats == 0 && holding.sign_ins == 0 {
            state.stopping = Some((id, Instant::now() + Duration::from_secs(30)));
        }
    }
    answer(req, holding)
}

fn answer(req: &Request, holding: Holding) -> Response {
    Response::ok(
        req.id,
        serde_json::json!({
            "ready": holding.is_clear(),
            "streaming_replies": holding.streaming_replies,
            "temporary_chats": holding.temporary_chats,
            "coding_sessions": holding.coding_sessions,
            "sign_ins": holding.sign_ins,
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
                "sign_ins": 0,
            })
        );
    }

    #[test]
    fn a_send_holds_the_core_before_registration_but_does_not_pin_a_route() {
        let (_dir, s) = shared();
        let req = Request {
            id: 8,
            method: "chat_send_message".into(),
            params: serde_json::json!({}),
        };
        let first = s.handover.begin(&req).unwrap();
        let second = s.handover.begin(&req).unwrap();
        assert_eq!(ask(&s)["ready"], false);
        assert!(s.chat.streams.is_idle());
        drop(first);
        assert_eq!(ask(&s)["streaming_replies"], true);
        let stream = Uuid::new_v4();
        let _cancel = s.chat.streams.try_register(Uuid::new_v4(), stream).unwrap();
        drop(second);
        assert_eq!(ask(&s)["ready"], false);
        s.chat.streams.unregister(stream);
        assert_eq!(ask(&s)["ready"], true);

        // Rejected or cancelled preflight never registers a stream.
        drop(s.handover.begin(&req).unwrap());
        assert_eq!(ask(&s)["ready"], true);
    }

    #[tokio::test]
    async fn only_the_host_can_reserve_an_idle_core_and_only_that_quit_can_release_it() {
        use super::super::ipc::{handle_local, handle_request_async};
        use serde_json::json;
        let (_dir, s) = shared();
        let id = Uuid::new_v4();
        let req = |method: &str, params| Request {
            id: 8,
            method: method.to_string(),
            params,
        };
        let reserve = json!({"reserve_quit": id});
        let login = req("account_sign_in", json!({}));
        let send = req("chat_send_message", json!({}));
        let socket = handle_request_async(&s, &req(METHOD, reserve.clone())).await;
        assert_eq!(socket.result.unwrap()["ready"], true);
        let pending = s.handover.begin(&login).unwrap();
        let busy = handle_local(&s, METHOD, reserve.clone());
        assert_eq!(busy.result.unwrap()["ready"], false);
        drop(s.handover.begin(&send).unwrap());
        drop(pending);
        assert_eq!(
            handle_local(&s, METHOD, reserve.clone()).result.unwrap()["ready"],
            true
        );
        handle_local(&s, METHOD, json!({"cancel_quit": Uuid::new_v4()}));
        for method in [
            "chat_send_message",
            "chat_create_thread",
            "account_sign_in",
            "near_account_start",
            "near_ai_credential_start",
        ] {
            let refused = handle_request_async(&s, &req(method, json!({}))).await;
            assert_eq!(refused.error.unwrap().message, "core-stopping");
        }
        assert!(
            s.handover
                .begin(&req("account_login_change", json!({"step":"status"})))
                .unwrap()
                .is_none()
        );
        handle_local(&s, METHOD, json!({"cancel_quit": id}));
        drop(s.handover.begin(&send).unwrap());
        handle_local(&s, METHOD, reserve);
        s.handover.0.lock().unwrap().stopping = Some((id, Instant::now()));
        drop(s.handover.begin(&login).unwrap());
        // Invalid requests and dropped futures must not strand a hold.
        let _ = handle_request_async(&s, &send).await;
        assert_eq!(ask(&s)["ready"], true);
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
    fn a_waiting_sign_in_holds_the_core() {
        let (_dir, s) = shared();
        let ended = super::super::native_identity::wait_for_test(s.store.dir());
        let answer = ask(&s);
        assert_eq!(answer["ready"], false);
        assert_eq!(answer["sign_ins"], 1);
        ended();
        assert_eq!(ask(&s)["ready"], true);
    }

    #[test]
    fn a_registered_browser_attempt_holds_the_core_even_before_task_start() {
        use super::super::nearai_credential::ceremony;
        let (_dir, s) = shared();
        ceremony::mark_waiting_for_test(s.store.dir(), "attempt");
        assert_eq!(ask(&s)["ready"], false);
        ceremony::mark_finished_for_test(s.store.dir(), "attempt", "failed");
        assert_eq!(ask(&s)["ready"], true);
    }

    #[test]
    fn a_dry_run_core_answers_too() {
        assert!(super::super::ipc::METHODS.contains(&METHOD));
        assert!(super::super::ipc::DEV_DRY_RUN_LOCAL_METHODS.contains(&METHOD));
    }
}
