# Gateway and Chat promises

Six promises about the Mac and Windows Gateway and Chat apps, each checked against a model of the code at commit `1015051`.
Open [mocks/index.html](mocks/index.html) for the broken paths drawn as screens, the charts, and the fixes to choose from.

This branch carries the recommended fix for each break. The table and the list below describe `1015051`, before the fixes.
The fixed models show that the fixes are enough if the code does what the models say; the models have not been redrawn from the new code.
Both apps built on macOS and Windows. Automated tests cover the service and client state changes.
The live sign-in, upload and cross-app flows still need an end-to-end walkthrough.

| Promise | Mac | Windows |
|---|---|---|
| 1. My message, files and settings apply only to the chat I'm looking at. | Breaks | Breaks |
| 2. After an account change, nothing from the old account is shown or saved. | Breaks | Breaks |
| 3. Undo always tells me truthfully what was recalled and what was sent. | Breaks | Breaks |
| 4. Nothing the other app does makes me restart setup or lose what I was doing. | Breaks | Breaks |
| 5. Cancel stops the action, or tells me it already happened. | Holds | Breaks |
| 6. A saved chat never loses or hides messages unless I delete them. | Breaks | Breaks |

What breaks:

- 1, Mac: `OnlyFilesYouSeeAreSent`. Only the files I can see are sent.
- 1, Mac and Windows: `CollectsOnlyWhereYouTurnedItOn`. A chat is collected only when I turned collection on in that chat.
- 1, Windows: `MessageGoesToTheChatOnScreen`. My message goes to the chat on screen.
- 1, Windows: `OnlyToolsYouTurnedOnInThisChat`. A new chat has only the tools I turned on in it.
- 2, Mac and Windows: `SettingsShowsThisAccount`. Settings shows the new account's answers.
- 2, Mac and Windows: `OldProfileIsNeverPublished`. The old account's profile is never published under the new one.
- 2, Mac and Windows: `NoWrongAccountMessageAfterTheSwitch`. Once the switch is done, nothing says that I am on the wrong account.
- 2, Windows: `HistoryShowsThisAccount`. History shows the new account's records.
- 2, Windows: `TrainingOnlyIfYouChoseIt`. Training is on for the new account only if I chose it for that account.
- 3, Mac: `LooksUndoneOnlyIfNothingWasSent`. Undo looks successful only when nothing was sent. A card that just closes looks successful.
- 3, Mac and Windows: `SaysSoWhenOnlySomeCameBack`. When only some came back, Undo says so.
- 3, Windows: `SaysGoneOnlyIfSomethingWasSent`. "Already gone out" is said only when something was sent.
- 4, Mac: `SetupNeverStartsOver`. Setup never goes back to Welcome by itself.
- 4, Mac and Windows: `ASignInIsNotLost`. A sign-in I am finishing in the browser is not lost.
- 4, Mac and Windows: `AReplyIsNotCutOff`. A reply is not cut off by the other app.
- 4, Mac and Windows: `ATemporaryChatIsNotLost`. A temporary chat is not lost to the other app.
- 4, Windows: `FoldersAreAskedOnce`. I am asked for my folders once.
- 5, Windows: `CancelStopsItOrTellsYou`. After Cancel, the account has not moved, or I was told that it did.
- 6, Mac and Windows: `ALongChatIsWholeOrSaysSo`. A long chat shows everything, or says what it left out.
- 6, Mac and Windows: `LaterMessagesStay`. Regenerate does not remove later messages.
- 6, Mac and Windows: `TheOldReplyStaysUntilThereIsANewOne`. A reply I have is not gone when its replacement never came.
- 6, Mac and Windows: `AFinishedReplyIsNotBlank`. A finished reply is not shown blank.

With all the recommended fixes in the models, every promise holds on both platforms.

## Models

Each model has two switches at the top. `WINDOWS` picks the platform. `FIXED` turns on the recommended fixes from `fixes.json`.

| Model | What it covers |
|---|---|
| `chat_scope` | Which chat a message, file, tool and Collect Trace setting reach |
| `account_settings` | Settings and History when you set up again as someone else |
| `login_change` | Switching the NEAR AI login, its Cancel and the wrong-account message |
| `folder_undo` | Undo after Submit all on a folder |
| `two_apps` | Both apps on one background service: setup, sign-in, replies, temporary chats |
| `chat_history` | Regenerate, long chats, and reopening while a reply is written |

## What the models leave out

- The models come from reading the code. No path has been played in the running apps, so treat each break as a likely bug until someone does.
- "Holds" covers only the actions in the model. For Cancel that is the login switch. Other Cancel buttons are not modelled. For Undo it is a folder, not a single trace.
- Mac: a late tool reply can put one chat's tool list on another until the chat list reloads.
- Mac: signing out in one app leaves the other showing Sign out until it reads the account again.
- Windows: an update of the Gateway that stops part way can leave uploads on hold in Chat until Chat quits.
- Neither model covers a reply that waits for a tool approval when its window is reopened.
- `two_apps` lets the service move at any time while both apps are open. In the apps the Gateway asks for 30 seconds after it connects.
- The Mac profile bug needs a public profile on the new account before Save is offered.
- Crashes, two people on one computer, and the Linux and Tauri apps are out of scope.

## Check again

    python3 check.py PATH_TO/flow-promises/flow-promises NEW_OUTPUT_DIR
    python3 surface.py NEW_OUTPUT_DIR

The skill is at https://github.com/zmanian/flow-promises. `check.py` runs every model on both platforms, as the code is and with the fixes.
`surface.py` copies the charts and redraws the page, and stops if a fixed model breaks. Do not edit `charts/` or `mocks/` by hand.
