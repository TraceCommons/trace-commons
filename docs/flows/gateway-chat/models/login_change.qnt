// Moving an account to another NEAR AI login, with the cancel and the wrong-account message.
module login_change {
  pure val WINDOWS = true
  pure val FIXED = false

  type State = {
    sheet: str,          // hidden, confirm, moving, done, closed
    refused: bool,       // the app shows "this is another account"
    serverLogin: str,    // the login the account accepts: Old, New
    deviceLogin: str,    // the login this computer holds
    call: str,           // none, atServer, storing
    cancelled: bool,
    told: bool,          // you were told that the change had already happened
  }
  var s: State

  action init = s' = { sheet: "hidden", refused: false, serverLogin: "Old", deviceLogin: "Old",
                       call: "none", cancelled: false, told: false }

  action YouSignInWithAnotherLoginAndAreRefused = all {
    s.sheet == "hidden", not(s.refused), s' = { ...s, refused: true },
  }
  action YouChooseUseADifferentAccountAndProveBoth = all {
    s.sheet == "hidden", s' = { ...s, sheet: "confirm" },
  }
  action YouPressSwitch = all {
    s.sheet == "confirm", s' = { ...s, sheet: "moving", call: "atServer" },
  }
  action YouPressCancelBeforeSwitch = all {
    s.sheet == "confirm", s' = { ...s, sheet: "closed", cancelled: true },
  }
  // The Mac disables Cancel while the switch runs. Windows closes the dialog at once.
  action YouPressCancelWhileItSwitches = all {
    s.sheet == "moving", WINDOWS, not(FIXED), s' = { ...s, sheet: "closed", cancelled: true },
  }
  action TheServerMovesTheAccount = all {
    s.call == "atServer", s' = { ...s, serverLogin: "New", call: "storing" },
  }
  action TheServerRefusesTheMove = all {
    s.call == "atServer",
    s' = { ...s, call: "none", sheet: if (s.cancelled) "closed" else "confirm" },
  }
  // The service stores the new login only while the change is still open. After a cancel it says nothing.
  action ThisComputerStoresTheNewLogin = all {
    s.call == "storing", not(s.cancelled),
    s' = { ...s, deviceLogin: "New", call: "none", sheet: "done", refused: if (FIXED) false else s.refused },
  }
  action TheServiceDropsTheNewLogin = all {
    s.call == "storing", s.cancelled, s' = { ...s, call: "none" },
  }
  action Done = all { s.sheet == "done" or (s.sheet == "closed" and s.call == "none"), s' = s }

  action step = any {
    YouSignInWithAnotherLoginAndAreRefused, YouChooseUseADifferentAccountAndProveBoth, YouPressSwitch,
    YouPressCancelBeforeSwitch, YouPressCancelWhileItSwitches, TheServerMovesTheAccount, TheServerRefusesTheMove,
    ThisComputerStoresTheNewLogin, TheServiceDropsTheNewLogin, Done,
  }

  // Promise 5: Cancel stops the action, or tells me it already happened.
  /// After Cancel, the account has not moved, or I was told that it did.
  val CancelStopsItOrTellsYou = s.cancelled and s.call == "none" and s.serverLogin == "New" implies s.told
  // Promise 2: After an account change, nothing from the old account is shown or saved.
  /// Once the switch is done, nothing says that I am on the wrong account.
  val NoWrongAccountMessageAfterTheSwitch = s.sheet == "done" implies not(s.refused)
}
