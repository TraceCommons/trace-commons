use super::*;

const MODEL: &str = "Qwen/Qwen3.8-27B";

fn tier(_: &str) -> String {
    "near_ai".into()
}

/// The two stores behind one face, so every rule below is checked on both.
enum Chat {
    Saved(tempfile::TempDir, ChatStore),
    Temporary(EphemeralStore),
}

impl Chat {
    fn both() -> [Self; 2] {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir.path()).unwrap();
        [
            Self::Saved(dir, store),
            Self::Temporary(EphemeralStore::new()),
        ]
    }

    fn create(&self) -> Uuid {
        match self {
            Self::Saved(_, s) => s.create_thread(MODEL, "near_ai", false).unwrap().id,
            Self::Temporary(s) => s.create_thread(MODEL, "near_ai", &|_| false).unwrap().id,
        }
    }

    fn finish(&self, thread: Uuid, message: Uuid, text: &str, status: ChatMessageStatus) {
        match self {
            Self::Saved(_, s) => {
                s.finalize_assistant_message(thread, message, text, status, None)
                    .unwrap();
            }
            Self::Temporary(s) => {
                s.finalize_assistant_message(thread, message, text, status, None);
            }
        }
    }

    fn ask(&self, thread: Uuid, question: &str, answer: &str) -> Uuid {
        let turn = Uuid::new_v4();
        let (_, reply) = match self {
            Self::Saved(_, s) => s.append_turn(thread, turn, question, &[], MODEL, "near_ai"),
            Self::Temporary(s) => s.append_turn(thread, turn, question, &[], MODEL, "near_ai"),
        }
        .unwrap();
        self.finish(thread, reply, answer, ChatMessageStatus::Complete);
        reply
    }

    fn regenerate(&self, thread: Uuid, reply: Uuid) -> Uuid {
        let turn = Uuid::new_v4();
        match self {
            Self::Saved(_, s) => s.prepare_regenerate(thread, turn, reply, MODEL, "near_ai"),
            Self::Temporary(s) => s.prepare_regenerate(thread, turn, reply, MODEL, "near_ai"),
        }
        .unwrap()
        .1
    }

    fn restore(&self, thread: Uuid) -> bool {
        match self {
            Self::Saved(_, s) => s.restore_unfinished(thread).unwrap(),
            Self::Temporary(s) => s.restore_unfinished(thread),
        }
    }

    fn select(&self, thread: Uuid, message: Uuid, index: usize) -> Result<(), ChatStoreError> {
        match self {
            Self::Saved(_, s) => s.select_version(thread, message, index),
            Self::Temporary(s) => s.select_version(thread, message, index),
        }
    }

    fn receipt(&self, thread: Uuid, message: Uuid) -> bool {
        let receipt = ChatReceipt {
            message_id: message,
            chat_id: Some("late".into()),
            ledger_row_id: None,
            model_id: MODEL.into(),
            tier: "near_ai".into(),
            proof: "verified".into(),
            signature_kind: None,
            signing_algo: None,
            signing_address: None,
            quote_sha256: None,
            mrtd: None,
            request_sha256: None,
            response_sha256: None,
            input_tokens: Some(3),
            output_tokens: Some(4),
            priced_micros: None,
            verified_at: None,
        };
        match self {
            Self::Saved(_, s) => s.save_receipt(&receipt).is_ok(),
            Self::Temporary(s) => s.save_receipt(thread, &receipt),
        }
    }

    fn messages(&self, thread: Uuid) -> Vec<ChatMessage> {
        match self {
            Self::Saved(_, s) => s.get_thread(thread, &tier).unwrap().unwrap().1,
            Self::Temporary(s) => s.get_thread(thread).unwrap().1,
        }
    }

    fn texts(&self, thread: Uuid) -> Vec<String> {
        self.messages(thread)
            .into_iter()
            .map(|m| m.content)
            .collect()
    }

    fn versions(&self, thread: Uuid) -> Vec<(Uuid, usize, usize)> {
        match self {
            Self::Saved(_, s) => s.versions(thread).unwrap(),
            Self::Temporary(s) => s.versions(thread),
        }
        .into_iter()
        .map(|v| (v.message_id, v.index, v.count))
        .collect()
    }
}

#[test]
fn a_finished_regenerate_keeps_the_old_reply_and_later_messages() {
    for chat in Chat::both() {
        let thread = chat.create();
        let first = chat.ask(thread, "q1", "a1");
        chat.ask(thread, "q2", "a2");
        assert!(chat.versions(thread).is_empty());

        let new = chat.regenerate(thread, first);
        chat.finish(thread, new, "b1", ChatMessageStatus::Complete);
        assert!(!chat.restore(thread), "a finished reply is not put back");
        assert_eq!(chat.texts(thread), ["q1", "b1"]);
        assert_eq!(chat.versions(thread), [(new, 2, 2)]);

        chat.select(thread, new, 1).unwrap();
        assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "a2"]);
        assert_eq!(chat.versions(thread), [(first, 1, 2)]);
        // The chat goes on from the version shown, and the other stays whole.
        chat.ask(thread, "q3", "a3");
        chat.select(thread, first, 2).unwrap();
        assert_eq!(chat.texts(thread), ["q1", "b1"]);
        chat.select(thread, new, 1).unwrap();
        assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "a2", "q3", "a3"]);
        let seqs: Vec<i64> = chat.messages(thread).iter().map(|m| m.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4, 5, 6]);
    }
}

#[test]
fn an_unfinished_regenerate_puts_everything_back() {
    for chat in Chat::both() {
        let thread = chat.create();
        let first = chat.ask(thread, "q1", "a1");
        chat.ask(thread, "q2", "a2");

        let empty = chat.regenerate(thread, first);
        chat.finish(thread, empty, "", ChatMessageStatus::Error);
        assert!(chat.restore(thread));
        assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "a2"]);
        assert!(
            chat.versions(thread).is_empty() || chat.versions(thread)[0].2 > 1,
            "a lone version offers nothing"
        );

        // Stopped part way: the words so far are kept as a version.
        let partial = chat.regenerate(thread, first);
        chat.finish(thread, partial, "half", ChatMessageStatus::Cancelled);
        assert!(chat.restore(thread));
        assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "a2"]);
        assert_eq!(chat.versions(thread), [(first, 1, 2)]);
        chat.select(thread, first, 2).unwrap();
        assert_eq!(chat.texts(thread), ["q1", "half"]);
    }
}

#[test]
fn retrying_a_reply_that_never_arrived_keeps_no_blank_version() {
    for chat in Chat::both() {
        let thread = chat.create();
        let blank = chat.ask(thread, "q1", "");
        let new = chat.regenerate(thread, blank);
        chat.finish(thread, new, "a1", ChatMessageStatus::Complete);
        assert_eq!(chat.texts(thread), ["q1", "a1"]);
        assert!(chat.versions(thread).is_empty());
    }
}

#[test]
fn a_part_regenerated_inside_a_version_comes_back_with_it() {
    for chat in Chat::both() {
        let thread = chat.create();
        let first = chat.ask(thread, "q1", "a1");
        let second = chat.ask(thread, "q2", "a2");
        let second_new = chat.regenerate(thread, second);
        chat.finish(thread, second_new, "b2", ChatMessageStatus::Complete);
        let first_new = chat.regenerate(thread, first);
        chat.finish(thread, first_new, "b1", ChatMessageStatus::Complete);
        assert_eq!(chat.versions(thread), [(first_new, 2, 2)]);

        chat.select(thread, first_new, 1).unwrap();
        assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "b2"]);
        assert_eq!(chat.versions(thread), [(first, 1, 2), (second_new, 2, 2)]);
    }
}

#[test]
fn a_receipt_that_settles_late_goes_with_its_version() {
    for chat in Chat::both() {
        let thread = chat.create();
        let first = chat.ask(thread, "q1", "a1");
        let new = chat.regenerate(thread, first);
        chat.finish(thread, new, "b1", ChatMessageStatus::Complete);
        assert!(chat.receipt(thread, first));
        assert!(chat.receipt(thread, first), "saved twice, as a poll does");
        assert!(
            !chat.receipt(thread, Uuid::new_v4()),
            "a message nobody has gets no receipt"
        );
        chat.select(thread, new, 1).unwrap();
        let shown = chat.messages(thread);
        let summary = shown[1].receipt_summary.as_ref().unwrap();
        assert_eq!(summary.proof, "verified");
        assert_eq!(summary.input_tokens, Some(3));
    }
}

#[test]
fn a_version_nobody_has_is_refused() {
    for chat in Chat::both() {
        let thread = chat.create();
        let first = chat.ask(thread, "q1", "a1");
        for index in [0, 1, 2] {
            assert_eq!(
                chat.select(thread, first, index),
                Err(ChatStoreError::InvalidParams)
            );
        }
        assert_eq!(
            chat.select(thread, Uuid::new_v4(), 1),
            Err(ChatStoreError::MessageNotFound)
        );
        assert_eq!(chat.texts(thread), ["q1", "a1"]);
    }
}

#[test]
fn a_core_that_stopped_mid_regenerate_shows_the_old_reply_on_start() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatStore::open_in_dir(dir.path()).unwrap();
    let chat = Chat::Saved(dir, store);
    let thread = chat.create();
    let first = chat.ask(thread, "q1", "a1");
    chat.ask(thread, "q2", "a2");
    chat.regenerate(thread, first);
    let Chat::Saved(dir, store) = chat else {
        unreachable!()
    };
    drop(store);

    let store = ChatStore::open_in_dir(dir.path()).unwrap();
    store.mark_orphaned_streaming_cancelled().unwrap();
    let chat = Chat::Saved(dir, store);
    assert_eq!(chat.texts(thread), ["q1", "a1", "q2", "a2"]);
    assert!(chat.versions(thread).is_empty());
}

#[test]
fn deleting_a_chat_deletes_its_versions_and_attachments_survive_a_switch() {
    let dir = tempfile::tempdir().unwrap();
    let store = ChatStore::open_in_dir(dir.path()).unwrap();
    let thread = store.create_thread(MODEL, "near_ai", false).unwrap().id;
    let chat = Chat::Saved(dir, store);
    let first = chat.ask(thread, "q1", "a1");
    let Chat::Saved(_, store) = &chat else {
        unreachable!()
    };
    let files = validate_attachments(&[ChatAttachmentInput {
        display_name: "notes.txt".into(),
        media_type: "text/plain".into(),
        content_text: Some("parked words".into()),
        path: None,
    }])
    .unwrap();
    store
        .append_turn(thread, Uuid::new_v4(), "q2", &files, MODEL, "near_ai")
        .unwrap();
    let new = chat.regenerate(thread, first);
    chat.finish(thread, new, "b1", ChatMessageStatus::Complete);
    chat.select(thread, new, 1).unwrap();
    let shown = store
        .get_thread_with_attachment_contents(thread, &tier)
        .unwrap()
        .unwrap()
        .1;
    assert_eq!(shown[2].attachment_contents[0].1, "parked words");

    store.delete_thread(thread).unwrap();
    let left: i64 = store
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM chat_versions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0);
}
