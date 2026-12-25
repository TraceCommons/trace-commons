// What Settings and History show and save after you set up again as someone else.
module account_settings {
  pure val WINDOWS = true
  pure val FIXED = false
  // The Mac re-reads on account and status changes. Windows Settings and History read once.
  pure val rereads = not(WINDOWS) or FIXED

  type State = {
    account: str,        // Old, None, New
    settings: str,       // closed, or whose answers the open Settings shows
    box: bool,           // the training box as Settings shows it
    granted: bool,       // training as the service holds it for this account
    chose: bool,         // you chose training for this account
    published: str,      // whose profile was last saved, under the account in use
    history: str,        // unread, or whose history is loaded
    historyOpen: bool,
    draft: str,          // none, or the account a typed, unsaved profile edit was made under
    otherBox: bool,      // you already changed another data-use box
  }
  var s: State

  action init = s' = { account: "Old", settings: "closed", box: false, granted: true, chose: true,
                       published: "none", history: "unread", historyOpen: false, draft: "none", otherBox: false }

  action YouOpenSettings = all {
    s.settings == "closed", s.account != "None",
    s' = { ...s, settings: s.account, box: s.granted },
  }
  action YouCloseSettings = all { s.settings != "closed",
    // Windows drops an unsaved profile edit with the window. The Mac keeps it for as long as the app runs.
    s' = { ...s, settings: "closed", draft: if (WINDOWS) "none" else s.draft },
  }
  action YouConfirmSetUpAgain = all {
    s.account == "Old", s.settings == "Old",
    s' = { ...s, account: "None", granted: false, chose: false, draft: if (FIXED) "none" else s.draft },
  }
  action YouFinishSetupWithoutTraining = all {
    s.account == "None",
    s' = { ...s, account: "New", granted: false, chose: false,
           settings: if (rereads and s.settings != "closed") "New" else s.settings,
           box: if (rereads) false else s.box,
           history: if (rereads and s.history != "unread") "New" else s.history },
  }
  action YouFinishSetupWithTraining = all {
    s.account == "None",
    s' = { ...s, account: "New", granted: true, chose: true,
           settings: if (rereads and s.settings != "closed") "New" else s.settings,
           box: if (rereads) true else s.box,
           history: if (rereads and s.history != "unread") "New" else s.history },
  }
  // Windows saves every box as shown. The Mac changes one use in the service's own list.
  action YouChangeAnotherDataUseBox = all {
    s.settings != "closed", s.account == "New", not(s.otherBox),
    s' = { ...s, otherBox: true, granted: if (WINDOWS and not(FIXED)) s.box else s.granted },
  }
  action YouChangeTheTrainingBox = all {
    s.settings != "closed", s.account == "New",
    s' = { ...s, box: not(s.box), granted: not(s.box), chose: not(s.box) },
  }
  action YouEditTheProfileWithoutSaving = all {
    s.settings != "closed", s.settings == s.account, s.draft == "none",
    s' = { ...s, draft: s.account },
  }
  // Reached once the new account has a public profile to edit.
  action YouSaveThePublicProfile = all {
    s.settings != "closed", s.account == "New",
    s' = { ...s, published: if (s.draft != "none") s.draft else s.settings, draft: "none" },
  }
  action YouOpenHistory = all {
    not(s.historyOpen), s.account != "None",
    s' = { ...s, historyOpen: true, history: if (s.history == "unread" or rereads) s.account else s.history },
  }
  action YouLeaveHistory = all { s.historyOpen, s' = { ...s, historyOpen: false } }
  action YouPressCheckForUpdates = all {
    s.historyOpen, s.account != "None", s' = { ...s, history: s.account },
  }

  action step = any {
    YouOpenSettings, YouCloseSettings, YouConfirmSetUpAgain, YouFinishSetupWithoutTraining, YouFinishSetupWithTraining,
    YouChangeAnotherDataUseBox, YouChangeTheTrainingBox, YouEditTheProfileWithoutSaving, YouSaveThePublicProfile, YouOpenHistory, YouLeaveHistory,
    YouPressCheckForUpdates,
  }

  // Promise 2: After an account change, nothing from the old account is shown or saved.
  /// Training is on for the new account only if I chose it for that account.
  val TrainingOnlyIfYouChoseIt = s.account == "New" and s.granted implies s.chose
  /// The old account's profile is never published under the new one.
  val OldProfileIsNeverPublished = s.published != "Old"
  /// Settings shows the new account's answers.
  val SettingsShowsThisAccount = s.account == "New" implies s.settings != "Old" and (s.settings != "closed" implies s.draft != "Old")
  /// History shows the new account's records.
  val HistoryShowsThisAccount = s.account == "New" and s.historyOpen implies s.history != "Old"
}
