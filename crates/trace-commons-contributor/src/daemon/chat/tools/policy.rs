//! Per-thread tool approval policy, session-scoped allowances, and pending
//! approval channels for Gateway Chat.
//!
//! All state lives strictly in memory and dies with the daemon.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::oneshot;
use uuid::Uuid;

use super::{ToolClass, ToolInvocation};

/// Unanswered approval prompts are automatically declined after 15 minutes.
pub const APPROVAL_WAIT: Duration = Duration::from_secs(15 * 60);

/// Maximum UTF-8 byte length for optional deny feedback sent back to the model.
pub const MAX_DENY_FEEDBACK_BYTES: usize = 2 * 1024;

/// Scope key for a per-chat write allowance: one tool (+ optional action) on
/// one target (folder id or `owner/repo`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GrantKey {
    pub tool: String,
    pub action: Option<String>,
    pub target: String,
}

impl GrantKey {
    /// The allowance key for `inv`, or `None` when it has no target to scope
    /// an allowance to.
    #[must_use]
    pub fn for_invocation(tool_name: &str, inv: &ToolInvocation) -> Option<Self> {
        let target = inv.grant_target.as_deref().filter(|t| !t.is_empty())?;
        Some(Self {
            tool: tool_name.to_string(),
            action: inv.action.clone(),
            target: target.to_string(),
        })
    }
}

/// User decision resolving a pending write approval prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    AllowForChat,
    Deny { feedback: Option<String> },
}

/// Policy gate outcome for a single tool invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    RunNow,
    Ask { offer_allow_for_chat: bool },
}

#[derive(Default)]
struct ThreadToolState {
    /// Keys that have been approved at least once since the last outside content.
    allowed_once: HashSet<GrantKey>,
    /// Keys allowed for the remainder of this chat (until outside content or delete).
    allowed_for_chat: HashSet<GrantKey>,
}

struct PendingApproval {
    thread_id: Uuid,
    tx: oneshot::Sender<Decision>,
}

/// Thread-safe in-memory coordinator for per-thread tool allowances and
/// pending approval waiters.
#[derive(Default)]
pub struct ToolSessions {
    threads: Mutex<HashMap<Uuid, ThreadToolState>>,
    pending: Mutex<HashMap<Uuid, PendingApproval>>,
}

impl std::fmt::Debug for ToolSessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolSessions").finish_non_exhaustive()
    }
}

impl ToolSessions {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_threads(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, ThreadToolState>> {
        self.threads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, PendingApproval>> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Decide whether `inv` may run immediately or must wait for user approval.
    #[must_use]
    pub fn gate(&self, thread: Uuid, tool_name: &str, inv: &ToolInvocation) -> Gate {
        match inv.class {
            ToolClass::Read => Gate::RunNow,
            ToolClass::AlwaysAsk | ToolClass::NotOffered => Gate::Ask {
                offer_allow_for_chat: false,
            },
            ToolClass::Write => {
                let Some(key) = GrantKey::for_invocation(tool_name, inv) else {
                    return Gate::Ask {
                        offer_allow_for_chat: false,
                    };
                };
                let map = self.lock_threads();
                if let Some(state) = map.get(&thread) {
                    if state.allowed_for_chat.contains(&key) {
                        return Gate::RunNow;
                    }
                    return Gate::Ask {
                        offer_allow_for_chat: state.allowed_once.contains(&key),
                    };
                }
                Gate::Ask {
                    offer_allow_for_chat: false,
                }
            }
        }
    }

    /// Record a user's approval decision for `key` in `thread`.
    pub fn record_decision(&self, thread: Uuid, key: &GrantKey, decision: &Decision) {
        if key.target.is_empty() {
            return;
        }
        let mut map = self.lock_threads();
        let state = map.entry(thread).or_default();
        match decision {
            Decision::Allow => {
                state.allowed_once.insert(key.clone());
            }
            Decision::AllowForChat => {
                state.allowed_once.insert(key.clone());
                state.allowed_for_chat.insert(key.clone());
            }
            Decision::Deny { .. } => {}
        }
    }

    /// Clear every allowance and "allowed once" mark for `thread` when outside
    /// content (web search, page fetch, or GitHub content authored by others)
    /// enters the conversation.
    pub fn note_outside_content(&self, thread: Uuid) {
        let mut map = self.lock_threads();
        if let Some(state) = map.get_mut(&thread) {
            state.allowed_once.clear();
            state.allowed_for_chat.clear();
        }
    }

    /// Forget all in-memory state for a deleted thread.
    pub fn forget_thread(&self, thread: Uuid) {
        self.lock_threads().remove(&thread);
        self.decline_all_pending_for(thread);
    }

    /// Register a pending approval waiter for `call_id` in `thread`.
    pub fn register_pending(&self, thread: Uuid, call_id: Uuid) -> oneshot::Receiver<Decision> {
        let (tx, rx) = oneshot::channel();
        self.lock_pending().insert(
            call_id,
            PendingApproval {
                thread_id: thread,
                tx,
            },
        );
        rx
    }

    /// Resolve a pending approval by `call_id`. Returns `false` if unknown or
    /// already resolved/timed out.
    pub fn resolve_pending(&self, call_id: Uuid, decision: Decision) -> bool {
        let Some(entry) = self.lock_pending().remove(&call_id) else {
            return false;
        };
        entry.tx.send(decision).is_ok()
    }

    /// Remove a pending entry without sending (e.g. on timeout/cancel cleanup).
    pub fn remove_pending(&self, call_id: Uuid) {
        self.lock_pending().remove(&call_id);
    }

    /// Decline every currently pending approval belonging to `thread`.
    pub fn decline_all_pending_for(&self, thread: Uuid) {
        let mut map = self.lock_pending();
        let ids: Vec<Uuid> = map
            .iter()
            .filter(|(_, entry)| entry.thread_id == thread)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                let _ = entry.tx.send(Decision::Deny { feedback: None });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::chat::tools::ToolGroup;
    use serde_json::json;

    fn write_inv(action: Option<&str>, target: &str) -> ToolInvocation {
        ToolInvocation {
            group: ToolGroup::Files,
            class: ToolClass::Write,
            action: action.map(str::to_string),
            target: Some(target.to_string()),
            grant_target: Some(target.to_string()),
            args: json!({}),
        }
    }

    #[test]
    fn allowance_is_scoped_and_ends_on_outside_content() {
        let sessions = ToolSessions::new();
        let thread = Uuid::new_v4();

        let inv_a = write_inv(Some("create"), "folder-1");
        let key_a = GrantKey {
            tool: "issue_write".into(),
            action: Some("create".into()),
            target: "folder-1".into(),
        };

        // 1. First write asks with no allow-for-chat offer.
        assert_eq!(
            sessions.gate(thread, "issue_write", &inv_a),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );

        // 2. After Allow, same key asks again, now offering allow-for-chat.
        sessions.record_decision(thread, &key_a, &Decision::Allow);
        assert_eq!(
            sessions.gate(thread, "issue_write", &inv_a),
            Gate::Ask {
                offer_allow_for_chat: true
            }
        );

        // 3. After AllowForChat, same key runs without asking.
        sessions.record_decision(thread, &key_a, &Decision::AllowForChat);
        assert_eq!(sessions.gate(thread, "issue_write", &inv_a), Gate::RunNow);

        // 4. Different action on the same tool still asks.
        let inv_b = write_inv(Some("update"), "folder-1");
        assert_eq!(
            sessions.gate(thread, "issue_write", &inv_b),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );

        // 5. Same tool on another target still asks.
        let inv_c = write_inv(Some("create"), "folder-2");
        assert_eq!(
            sessions.gate(thread, "issue_write", &inv_c),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );

        // 6. AlwaysAsk asks even after a grant.
        let always = ToolInvocation {
            group: ToolGroup::GitHub,
            class: ToolClass::AlwaysAsk,
            action: Some("create".into()),
            target: Some("folder-1".into()),
            grant_target: Some("folder-1".into()),
            args: json!({}),
        };
        assert_eq!(
            sessions.gate(thread, "issue_write", &always),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );

        // 7. After note_outside_content, the granted key asks again with no offer.
        sessions.note_outside_content(thread);
        assert_eq!(
            sessions.gate(thread, "issue_write", &inv_a),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );

        // 8. resolve_pending on an unknown id returns false.
        assert!(!sessions.resolve_pending(Uuid::new_v4(), Decision::Allow));
    }
}
