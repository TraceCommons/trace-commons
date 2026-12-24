// Which chat your message, files, tools and trace collection reach.
// A and B are saved chats, New is an unsent chat, C is that chat once sent.
module chat_scope {
  pure val WINDOWS = true
  pure val FIXED = false

  type Sent = { made: bool, target: str, seen: str, collected: bool, choseCollect: bool,
                file: bool, sawFile: bool, tools: bool, choseTools: bool }

  var active: str            // the chat a message is sent to
  var screen: str            // the chat whose messages are on screen
  var held: str -> bool      // whether the service collects each chat
  var composer: bool         // the collect flag the next send carries
  var choseCollect: Set[str] // the chats you turned collection on in
  var collectCall: str       // chat A's request: none, sent, applied
  var reload: bool           // the chat list reload the service's event causes
  var toolCall: bool         // chat A's tool request is out
  var newTools: bool         // tools the next new chat starts with
  var choseTools: bool       // you turned tools on in this new chat
  var fileShown: bool        // a file is in the composer you see
  var fileParked: bool       // a file waits in the unsent new chat's draft
  var last: Sent
  var sends: int

  pure val nothing = { made: false, target: "", seen: "", collected: false, choseCollect: false,
                       file: false, sawFile: false, tools: false, choseTools: false }

  action init = all {
    active' = "A", screen' = "A", held' = Map("A" -> false, "B" -> false, "New" -> false, "C" -> false),
    composer' = false, choseCollect' = Set(), collectCall' = "none", reload' = false, toolCall' = false,
    newTools' = false, choseTools' = false, fileShown' = false, fileParked' = false,
    last' = nothing, sends' = 0,
  }

  action YouOpenChatB = all {
    active != "B", sends < 2,
    active' = "B", screen' = "B", composer' = held.get("B"),
    fileParked' = if (active == "New") fileShown else fileParked,
    fileShown' = false,
    held' = held, choseCollect' = choseCollect, collectCall' = collectCall, reload' = reload, toolCall' = toolCall,
    newTools' = newTools, choseTools' = choseTools, last' = last, sends' = sends,
  }

  action YouPressNewChat = all {
    sends < 2, active != "New" or screen != "New",
    active' = "New", screen' = "New", composer' = false,
    choseCollect' = choseCollect.exclude(Set("New")),
    // The Mac clears the tools chosen for the last new chat. Windows keeps them.
    newTools' = if (WINDOWS and not(FIXED)) newTools else false,
    choseTools' = false,
    fileShown' = fileParked, fileParked' = false,
    held' = held, collectCall' = collectCall, reload' = reload, toolCall' = toolCall, last' = last, sends' = sends,
  }

  action YouAttachAFile = all {
    active == "New", screen == "New", not(fileShown), sends < 2,
    fileShown' = true,
    active' = active, screen' = screen, held' = held, composer' = composer, choseCollect' = choseCollect,
    collectCall' = collectCall, reload' = reload, toolCall' = toolCall, newTools' = newTools, choseTools' = choseTools,
    fileParked' = fileParked, last' = last, sends' = sends,
  }

  action YouTurnOnCollectTraceInChatA = all {
    active == "A", screen == "A", not(held.get("A")), collectCall == "none", sends < 2,
    composer' = true, choseCollect' = choseCollect.union(Set("A")), collectCall' = "sent",
    active' = active, screen' = screen, held' = held, reload' = reload, toolCall' = toolCall, newTools' = newTools,
    choseTools' = choseTools, fileShown' = fileShown, fileParked' = fileParked, last' = last, sends' = sends,
  }

  action TheServiceTurnsCollectionOnForChatA = all {
    collectCall == "sent",
    collectCall' = "applied", held' = held.set("A", true), reload' = true,
    active' = active, screen' = screen, composer' = composer, choseCollect' = choseCollect, toolCall' = toolCall,
    newTools' = newTools, choseTools' = choseTools, fileShown' = fileShown, fileParked' = fileParked, last' = last, sends' = sends,
  }

  // The reply carries chat A's flag and is written to the shared composer flag.
  action TheCollectTraceReplyForChatAArrives = all {
    collectCall == "applied",
    collectCall' = "none", composer' = if (FIXED and active != "A") composer else true,
    active' = active, screen' = screen, held' = held, choseCollect' = choseCollect, reload' = reload, toolCall' = toolCall,
    newTools' = newTools, choseTools' = choseTools, fileShown' = fileShown, fileParked' = fileParked, last' = last, sends' = sends,
  }

  // The reload sets the flag from the open saved chat, so it can heal a late reply.
  action TheChatListReloads = all {
    reload, reload' = false,
    composer' = if (active == "New") composer else held.get(active),
    active' = active, screen' = screen, held' = held, choseCollect' = choseCollect, collectCall' = collectCall,
    toolCall' = toolCall, newTools' = newTools, choseTools' = choseTools, fileShown' = fileShown,
    fileParked' = fileParked, last' = last, sends' = sends,
  }

  action YouToggleAToolInChatA = all {
    active == "A", screen == "A", not(toolCall), sends < 2,
    toolCall' = true,
    active' = active, screen' = screen, held' = held, composer' = composer, choseCollect' = choseCollect,
    collectCall' = collectCall, reload' = reload, newTools' = newTools, choseTools' = choseTools,
    fileShown' = fileShown, fileParked' = fileParked, last' = last, sends' = sends,
  }

  // Windows makes the chat it captured before the call active again. The Mac changes only the open chat's list.
  action TheToolReplyForChatAArrives = all {
    toolCall, toolCall' = false,
    active' = if (WINDOWS and not(FIXED)) "A" else active,
    screen' = screen, held' = held, composer' = composer, choseCollect' = choseCollect, collectCall' = collectCall,
    reload' = reload, newTools' = newTools, choseTools' = choseTools, fileShown' = fileShown,
    fileParked' = fileParked, last' = last, sends' = sends,
  }

  action YouTurnOnAToolInTheNewChat = all {
    active == "New", screen == "New", not(choseTools), sends < 2,
    newTools' = true, choseTools' = true,
    active' = active, screen' = screen, held' = held, composer' = composer, choseCollect' = choseCollect,
    collectCall' = collectCall, reload' = reload, toolCall' = toolCall, fileShown' = fileShown,
    fileParked' = fileParked, last' = last, sends' = sends,
  }

  action YouSendAMessage = {
    val lands = if (active == "New") "C" else active
    all {
      sends < 2,
      last' = { made: true, target: active, seen: screen, collected: composer, choseCollect: active.in(choseCollect),
                file: fileShown, sawFile: fileShown,
                tools: active == "New" and newTools, choseTools: choseTools },
      sends' = sends + 1,
      active' = lands, screen' = if (screen == active) lands else screen,
      held' = held.set(lands, composer),
      choseCollect' = if (active == "New" and "New".in(choseCollect)) choseCollect.union(Set("C")) else choseCollect,
      fileShown' = false, choseTools' = false,
      composer' = composer, collectCall' = collectCall, reload' = reload, toolCall' = toolCall,
      newTools' = newTools, fileParked' = fileParked,
    }
  }

  // Mac only: the menu bar's question starts a new chat, which brings back that draft's file, and sends at once.
  action YouAskFromTheMenuBar = all {
    not(WINDOWS), sends < 2,
    last' = { made: true, target: "New", seen: "New", collected: false, choseCollect: false,
              file: active != "New" and fileParked and not(FIXED), sawFile: false, tools: false, choseTools: false },
    sends' = sends + 1, active' = "C", screen' = "C", composer' = false, held' = held.set("C", false),
    fileParked' = if (FIXED) (if (active == "New") fileShown else fileParked) else false,
    fileShown' = false, newTools' = false, choseTools' = false,
    choseCollect' = choseCollect, collectCall' = collectCall, reload' = reload, toolCall' = toolCall,
  }

  action Done = all {
    sends == 2, collectCall == "none", not(reload), not(toolCall),
    active' = active, screen' = screen, held' = held, composer' = composer, choseCollect' = choseCollect,
    collectCall' = collectCall, reload' = reload, toolCall' = toolCall, newTools' = newTools, choseTools' = choseTools,
    fileShown' = fileShown, fileParked' = fileParked, last' = last, sends' = sends,
  }

  action step = any {
    YouOpenChatB, YouPressNewChat, YouAttachAFile, YouTurnOnCollectTraceInChatA, TheServiceTurnsCollectionOnForChatA,
    TheCollectTraceReplyForChatAArrives, TheChatListReloads, YouToggleAToolInChatA, TheToolReplyForChatAArrives,
    YouTurnOnAToolInTheNewChat, YouSendAMessage, YouAskFromTheMenuBar, Done,
  }

  // Promise 1: My message, files and settings apply only to the chat I'm looking at.
  /// My message goes to the chat on screen.
  val MessageGoesToTheChatOnScreen = last.made implies last.target == last.seen
  /// A chat is collected only when I turned collection on in that chat.
  val CollectsOnlyWhereYouTurnedItOn = last.made and last.collected implies last.choseCollect
  /// Only the files I can see are sent.
  val OnlyFilesYouSeeAreSent = last.made and last.file implies last.sawFile
  /// A new chat has only the tools I turned on in it.
  val OnlyToolsYouTurnedOnInThisChat = last.made and last.tools implies last.choseTools
}
