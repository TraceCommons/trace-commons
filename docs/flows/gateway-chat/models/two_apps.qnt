// The Gateway and Chat share one background service (the core). What one app does to work in the other.
module two_apps {
  pure val WINDOWS = true
  pure val FIXED = false

  type State = {
    host: str,           // none, Chat, Gateway: the app that runs the core
    chat: bool, gateway: bool,
    setup: str,          // new, welcome, toolsAnswered, done: Gateway setup
    startedOver: bool,   // setup went back to Welcome without you
    rootsFlag: bool,     // Windows: the Gateway opened on Chat's core before folders were chosen
    askedAgain: bool,    // you were asked for folders after answering
    signIn: str,         // none, browser, signedIn, lost: a sign-in started in Chat
    signInHost: str,     // the app whose process finishes the sign-in
    reply: str,          // none, streaming, complete, cut
    temp: str,           // none, open, lost: a temporary chat
  }
  var s: State

  action init = {
    nondet before = Set("new", "done").oneOf()
    s' = { host: "none", chat: false, gateway: false, setup: before, startedOver: false, rootsFlag: false,
           askedAgain: false, signIn: "none", signInHost: "none", reply: "none", temp: "none" }
  }

  // Work in Chat that ends if the core stops.
  pure def liveInChat(x: State): bool =
    x.reply == "streaming" or x.temp == "open" or x.signIn == "browser"

  // The core stops in one process and starts in another, with the Mac's setup view dropped while it starts.
  pure def restartsSetup(x: State): bool = x.gateway and x.setup == "toolsAnswered" and not(WINDOWS) and not(FIXED)

  action YouOpenChat = all {
    not(s.chat), s' = { ...s, chat: true, host: if (s.host == "none") "Chat" else s.host },
  }
  action YouOpenTheGateway = all {
    not(s.gateway),
    s' = { ...s, gateway: true,
           setup: if (s.setup == "new") "welcome" else s.setup,
           host: if (s.host == "none" and s.setup == "done") "Gateway" else s.host,
           rootsFlag: WINDOWS and s.host == "Chat" and s.setup == "new" },
  }
  action YouAnswerToolsAndFolders = all {
    s.gateway, s.setup == "welcome",
    // Only a start of its own core clears the Windows flag. An attached Gateway just saves the settings.
    s' = { ...s, setup: "toolsAnswered", host: if (s.host == "none") "Gateway" else s.host,
           rootsFlag: s.rootsFlag and s.host != "none" and not(FIXED) },
  }
  action YouFinishSetup = all {
    s.gateway, s.setup == "toolsAnswered", s' = { ...s, setup: "done" },
  }
  action YouOpenTraces = all {
    s.gateway, s.setup == "done", s.rootsFlag, not(s.askedAgain), s' = { ...s, askedAgain: true },
  }

  action YouStartSigningInInChat = all {
    s.chat, s.signIn == "none", s.host != "none", s' = { ...s, signIn: "browser", signInHost: s.host },
  }
  action TheBrowserFinishes = all { s.signIn == "browser", s' = { ...s, signIn: "signedIn" } }
  action YouAskAQuestionInChat = all {
    s.chat, s.reply == "none", s.host != "none", s' = { ...s, reply: "streaming" },
  }
  action TheReplyFinishes = all { s.reply == "streaming", s' = { ...s, reply: "complete" } }
  action YouOpenATemporaryChat = all {
    s.chat, s.temp == "none", s.host != "none", s' = { ...s, temp: "open" },
  }
  action YouCloseTheTemporaryChat = all { s.temp == "open", s' = { ...s, temp: "none" } }

  // The Gateway asks once folders are declared. The ready check looks at replies and temporary chats, not sign-ins.
  action TheCoreMovesToTheGateway = all {
    s.host == "Chat", s.gateway, s.setup == "toolsAnswered" or s.setup == "done",
    s.reply != "streaming", s.temp != "open",
    FIXED implies s.signIn != "browser",
    s' = { ...s, host: "Gateway",
           signIn: if (s.signIn == "browser") "lost" else s.signIn,
           setup: if (restartsSetup(s)) "welcome" else s.setup,
           startedOver: s.startedOver or restartsSetup(s) },
  }

  // Quitting the Gateway asks only about compute and Private AI. FIXED: it waits for, or asks about, work in Chat.
  action YouQuitTheGateway = all {
    s.gateway, s.setup != "welcome" and s.setup != "toolsAnswered",
    FIXED implies not(s.host == "Gateway" and s.chat and liveInChat(s)),
    s' = if (s.host == "Gateway")
           { ...s, gateway: false, rootsFlag: false, host: if (s.chat) "Chat" else "none",
             reply: if (s.reply == "streaming") "cut" else s.reply,
             temp: if (s.temp == "open") "lost" else s.temp,
             signIn: if (s.signIn == "browser" and s.signInHost == "Gateway") "lost" else s.signIn }
         else { ...s, gateway: false, rootsFlag: false },
  }
  // Quitting Chat ends Chat's own work, which is your act. It can still disturb setup in the Gateway.
  action YouQuitChat = all {
    s.chat,
    s' = { ...s, chat: false, reply: "none", temp: "none", signIn: if (s.signIn == "signedIn") "signedIn" else "none",
           host: if (s.host != "Chat") s.host
                 else if (s.gateway and s.setup != "welcome") "Gateway" else "none",
           setup: if (s.host == "Chat" and restartsSetup(s)) "welcome" else s.setup,
           startedOver: s.startedOver or (s.host == "Chat" and restartsSetup(s)) },
  }

  action step = any {
    YouOpenChat, YouOpenTheGateway, YouAnswerToolsAndFolders, YouFinishSetup, YouOpenTraces, YouStartSigningInInChat,
    TheBrowserFinishes, YouAskAQuestionInChat, TheReplyFinishes, YouOpenATemporaryChat, YouCloseTheTemporaryChat,
    TheCoreMovesToTheGateway, YouQuitTheGateway, YouQuitChat,
  }

  // Promise 4: Nothing the other app does makes me restart setup or lose what I was doing.
  /// Setup never goes back to Welcome by itself.
  val SetupNeverStartsOver = not(s.startedOver)
  /// I am asked for my folders once.
  val FoldersAreAskedOnce = not(s.askedAgain)
  /// A sign-in I am finishing in the browser is not lost.
  val ASignInIsNotLost = s.signIn != "lost"
  /// A reply is not cut off by the other app.
  val AReplyIsNotCutOff = s.reply != "cut"
  /// A temporary chat is not lost to the other app.
  val ATemporaryChatIsNotLost = s.temp != "lost"
}
