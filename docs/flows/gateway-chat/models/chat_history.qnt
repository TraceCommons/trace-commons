// One saved chat: two questions, two replies. Regenerate, long chats, and reopening while a reply is written.
module chat_history {
  // Mac and Windows share the service and the same client steps here, so WINDOWS changes nothing.
  pure val WINDOWS = true
  pure val FIXED = false

  type State = {
    long: bool,          // the chat is over the shared connection's 768 KB limit
    otherHosts: bool,    // the other app runs the service, so this chat is read over the socket
    window: bool,
    first: str,          // stored first reply: old, new, gone
    second: str,         // stored second reply: old, writing, gone
    stream: str,         // none, regenerate, answer
    owned: bool,         // this window follows the reply being written
    shown: str,          // what the window shows: whole, cutShort, blankReply
  }
  var s: State

  action init = {
    nondet l = Set(true, false).oneOf()
    nondet o = Set(true, false).oneOf()
    s' = { long: l, otherHosts: o, window: false, first: "old", second: "old", stream: "none", owned: false, shown: "whole" }
  }

  pure def read(x: State): str =
    if (x.long and x.otherHosts and not(FIXED)) "cutShort" else "whole"

  // Opening reads the stored messages. It does not take up a reply that is still being written.
  action YouOpenTheChat = all {
    not(s.window), s' = { ...s, window: true, shown: read(s), owned: false },
  }
  action YouCloseTheWindow = all { s.window, s' = { ...s, window: false, owned: false } }
  // The service deletes this reply and every later one before it asks for a new one.
  action YouRegenerateTheFirstReply = all {
    s.window, s.stream == "none", s.first == "old", s.second == "old",
    s' = { ...s, stream: "regenerate", owned: true,
           first: if (FIXED) "old" else "gone", second: if (FIXED) "old" else "gone" },
  }
  action YouAskTheSecondQuestionAgain = all {
    s.window, s.stream == "none", s.second == "old", s' = { ...s, stream: "answer", owned: true, second: "writing" },
  }
  // FIXED: a finished new reply is kept beside the old one, so later turns stay.
  action TheNewReplyFinishes = all {
    s.stream != "none",
    s' = { ...s, stream: "none", owned: false,
           first: if (s.stream == "regenerate" and not(FIXED)) "new" else s.first,
           second: if (s.stream == "answer") "old" else s.second,
           shown: if (s.window and not(s.owned) and not(FIXED)) "blankReply" else s.shown },
  }
  action TheNewReplyFailsOrYouStopIt = all {
    s.stream == "regenerate", s' = { ...s, stream: "none", owned: false },
  }

  action step = any {
    YouOpenTheChat, YouCloseTheWindow, YouRegenerateTheFirstReply, YouAskTheSecondQuestionAgain, TheNewReplyFinishes,
    TheNewReplyFailsOrYouStopIt,
  }

  // Promise 6: A saved chat never loses or hides messages unless I delete them.
  /// A reply I have is not gone when its replacement never came.
  val TheOldReplyStaysUntilThereIsANewOne = s.stream == "none" implies s.first != "gone"
  /// Regenerate does not remove later messages.
  val LaterMessagesStay = s.second != "gone"
  /// A long chat shows everything, or says what it left out.
  val ALongChatIsWholeOrSaysSo = s.window implies s.shown != "cutShort"
  /// A finished reply is not shown blank.
  val AFinishedReplyIsNotBlank = s.window implies s.shown != "blankReply"
}
