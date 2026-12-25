// Submit all on a folder, then Undo. Two traces can be sent; the folder may also hold one that needs review.
module folder_undo {
  pure val WINDOWS = true
  pure val FIXED = false

  type State = {
    phase: str,          // ready, card, undoing, ended
    heldTrace: bool,     // the folder also has a trace the service did not approve
    approved: int, uploaded: int, recalled: int,
    holdOver: bool,
    heldAsked: bool, failed: bool,  // Windows: a cancel that failed
    says: str,           // nothing, allBack, alreadyGone, counts, unknown, closed
  }
  var s: State

  action init = {
    nondet h = Set(true, false).oneOf()
    s' = { phase: "ready", heldTrace: h, approved: 0, uploaded: 0, recalled: 0, holdOver: false,
           heldAsked: false, failed: false, says: "nothing" }
  }

  action YouPressSubmitAll = all { s.phase == "ready", s' = { ...s, phase: "card", approved: 2 } }
  action TheHoldEnds = all { s.approved > 0, not(s.holdOver), s' = { ...s, holdOver: true } }
  action ATraceUploads = all {
    s.holdOver, s.approved > 0, s' = { ...s, approved: s.approved - 1, uploaded: s.uploaded + 1 },
  }
  // Windows takes the card away on a one-second tick after the hold ends. The Mac's card has no timer.
  action TheUndoCardGoesAway = all {
    WINDOWS, s.phase == "card", s.holdOver, s' = { ...s, phase: "ended" },
  }
  // The Mac asks once for the folder; the service recalls what is still approved and answers with the count.
  action YouPressUndoOnTheMac = all {
    not(WINDOWS), s.phase == "card",
    s' = { ...s, phase: "ended", recalled: s.approved, approved: 0,
           says: if (not(FIXED)) "closed" else if (s.uploaded == 0) "allBack" else "counts" },
  }
  // Windows asks for each trace it last listed, the held one included.
  action YouPressUndoOnWindows = all { WINDOWS, s.phase == "card", s' = { ...s, phase: "undoing" } }
  action ATraceIsRecalled = all {
    s.phase == "undoing", s.approved > 0, s' = { ...s, approved: s.approved - 1, recalled: s.recalled + 1 },
  }
  action TheRecallOfTheHeldTraceIsRefused = all {
    s.phase == "undoing", s.heldTrace, not(s.heldAsked), not(FIXED),
    s' = { ...s, heldAsked: true, failed: true },
  }
  action TheUndoEnds = all {
    s.phase == "undoing", s.approved == 0, s.heldTrace implies (s.heldAsked or FIXED),
    s' = { ...s, phase: "ended",
           says: if (FIXED) (if (s.uploaded == 0) "allBack" else "counts")
                 else if (s.failed or s.uploaded > 0) "alreadyGone" else "allBack" },
  }
  // Windows treats a service that does not answer as a trace that has gone.
  action TheServiceDoesNotAnswerTheUndo = all {
    s.phase == "undoing", s.approved > 0,
    s' = { ...s, phase: "ended", says: if (FIXED) "unknown" else "alreadyGone" },
  }
  action Done = all { s.phase == "ended", s.approved == 0, s' = s }

  action step = any {
    YouPressSubmitAll, TheHoldEnds, ATraceUploads, TheUndoCardGoesAway, YouPressUndoOnTheMac, YouPressUndoOnWindows,
    ATraceIsRecalled, TheRecallOfTheHeldTraceIsRefused, TheUndoEnds, TheServiceDoesNotAnswerTheUndo, Done,
  }

  // Promise 3: Undo always tells me truthfully what was recalled and what was sent.
  /// Undo looks successful only when nothing was sent. A card that just closes looks successful.
  val LooksUndoneOnlyIfNothingWasSent = s.says == "allBack" or s.says == "closed" implies s.uploaded == 0
  /// "Already gone out" is said only when something was sent.
  val SaysGoneOnlyIfSomethingWasSent = s.says == "alreadyGone" implies s.uploaded > 0
  /// When only some came back, Undo says so.
  val SaysSoWhenOnlySomeCameBack = s.recalled > 0 and s.uploaded > 0 and s.phase == "ended" implies s.says == "counts" or s.says == "unknown"
}
