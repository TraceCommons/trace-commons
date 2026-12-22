import TCBridge
import TCDesign
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The Inference tab against the legacy Private AI destination: the
/// switch, sign-in and tools keep every binding, gate and core sentence.
@MainActor
final class InferenceParityTests: XCTestCase {
    static func text(_ rel: String) throws -> String {
        try String(contentsOf: GlassSurfaceRulesTests.root.appendingPathComponent(rel), encoding: .utf8)
    }

    /// A write is taken only when the core's rule confirms it: the marker
    /// echoed and the switch where it was asked to be.
    func test_aWriteIsConfirmedByTheCoresRule() {
        let state = DaemonData.PrivateInferenceState(state: "running", port: 4100)
        let echoed = DaemonData.PrivateAISwitch(on: true, offerSeen: true, state: state)
        var asked: (Bool?, Bool?, Bool?)?
        XCTAssertTrue(InferenceStore.confirmed(echoed, requested: true) { asked = ($0, $1, $2); return true })
        XCTAssertEqual(asked?.0, true)
        XCTAssertEqual(asked?.1, true)
        XCTAssertEqual(asked?.2, true)
        XCTAssertFalse(InferenceStore.confirmed(echoed, requested: true) { _, _, _ in false })
    }

    /// The rule is asked (requested, echoed marker, echoed switch), in that
    /// order: an asymmetric reply tells a swapped pair apart.
    func test_theRuleIsAskedInItsOwnOrder() {
        let echoed = DaemonData.PrivateAISwitch(on: false, offerSeen: true, state: nil)
        var asked: (Bool?, Bool?, Bool?)?
        _ = InferenceStore.confirmed(echoed, requested: false) { asked = ($0, $1, $2); return true }
        XCTAssertEqual(asked?.0, false)
        XCTAssertEqual(asked?.1, true)
        XCTAssertEqual(asked?.2, false)
    }

    /// Through the core's real rule: a confirmed write (off, which a
    /// swapped argument order would refuse) is taken and clears any refusal.
    func test_aConfirmedWriteIsTakenThroughTheRealRule() async {
        let store = InferenceStore(client: SampleDaemonClient(.normalDay))
        await store.setPrivateAI(on: false, unconfirmed: "refused")
        XCTAssertEqual(store.privateAI?.on, false)
        XCTAssertNil(store.privateAIRefusal)
        XCTAssertFalse(store.privateAIBusy)
        await store.setPrivateAI(on: true, unconfirmed: "refused")
        XCTAssertEqual(store.privateAI?.on, true)
        XCTAssertNil(store.privateAIRefusal)
    }

    /// A write the daemon never answered is refused in the core's words
    /// and never reads as on.
    func test_anUnansweredWriteIsRefusedAndNeverReadsAsOn() async {
        let store = InferenceStore(client: SampleDaemonClient(.coreDown))
        await store.setPrivateAI(on: true, unconfirmed: "refused")
        XCTAssertEqual(store.privateAIRefusal, "refused")
        XCTAssertNil(store.privateAI)
        XCTAssertFalse(store.privateAIBusy)
        store.dismissPrivateAIRefusal()
        XCTAssertNil(store.privateAIRefusal)

        let detached = InferenceStore(client: nil)
        await detached.setPrivateAI(on: true, unconfirmed: "refused")
        XCTAssertEqual(detached.privateAIRefusal, "refused")
        XCTAssertNil(detached.privateAI)
    }

    /// The switch is read with the rest of the tab, and a new client
    /// forgets the old one's switch and refusal.
    func test_theSwitchIsReadOnLoadAndForgottenOnAttach() async {
        let store = InferenceStore(client: SampleDaemonClient(.normalDay))
        await store.load()
        XCTAssertNotNil(store.privateAI)
        store.attach(nil)
        XCTAssertNil(store.privateAI)
        XCTAssertNil(store.privateAIRefusal)
    }

    /// A switch nobody could read is never drawn on, and the state comes
    /// from the tone, never from the switch.
    func test_theSwitchFailsClosedAndTheStateReadsTheTone() throws {
        let source = try Self.text("Views/PrivateInferenceView.swift")
        for needle in ["copy.offerWhat", "copy.offerExposure", "copy.settingsToggle", "copy.settingsAppliesAtOnce",
                       "PrivateInferenceSurface.stateLine(", "PrivateInferenceSurface.tone(", "PrivateInferenceSurface.servingLine(",
                       "isOn ?? false", "busy || isOn == nil", "GlassToggleStyle(.settings)",
                       "let label = Self.stateLabel(state: state, copy: copy, calls: calls)",
                       "GlassStatusLabel(label.line, status: label.status)",
                       "eyebrow: copy.panelConnectionEyebrow, title: copy.settingsTitle,",
                       "GlassAlert(refusal)",
                       "Button(ActionNoticeWords.coreDismissWord ?? ActionNoticeWords.dismissWord, action: onDismiss)"] {
            XCTAssertTrue(source.contains(needle), "PrivateInferenceView.swift lacks \(needle)")
        }
        XCTAssertFalse(source.contains("privateInferenceOn ? .on"), "the state must come from the tone, not the switch")
        // P24: #1146's connection panel is never collapsed, so the
        // exposure paragraph and the switch are always on screen.
        XCTAssertFalse(source.contains("GlassExpander("), "the connection panel collapses again")
        XCTAssertFalse(source.contains("if isOpen {"), "the exposure words hide behind a disclosure again")
        XCTAssertEqual(source.components(separatedBy: "GlassStatusLabel(").count - 1, 1,
                       "the card's one state label is the only status drawn")
        XCTAssertFalse(source.contains("static func palette("), "the TC palette left with the legacy queue")
        XCTAssertFalse(source.contains("ActionMessageBanner(text:"), "the refusal is the card's, not a legacy banner")
        XCTAssertEqual(PrivateInferenceIndicator.status(.clear), .on)
        for tone in [PrivateInferenceTone.held, .attention, .refused, .neutral] {
            XCTAssertNotEqual(PrivateInferenceIndicator.status(tone), .on, "\(tone) must never read as working")
        }
        try LegacySymbols.assertClean("Views/PrivateInferenceView.swift")
    }

    /// The core's own copy and calls, as `AppModel` wires them.
    private static let coreCalls = PrivateInferenceCalls(
        stateLine: { TCPrivateInference.stateLine(state: $0) },
        stateTone: { TCPrivateInference.stateTone(state: $0) },
        servingLine: { TCPrivateInference.servingLine(port: $0) },
        shouldOffer: { TCPrivateInference.shouldOffer(answered: $0, on: $1) },
        quitNeedsNotice: { TCPrivateInference.quitNeedsNotice(on: $0, state: $1) },
        menuWord: { TCPrivateInference.menuWord(state: $0) },
        menuTone: { TCPrivateInference.menuTone(state: $0) })

    /// The state label reads the listener's report alone: a refusal is red,
    /// an unreported state is never on, and a line the core could not give
    /// falls back to its unknown sentence.
    func test_theStateLabelReadsTheReportNeverTheSwitch() throws {
        let copy = try XCTUnwrap(PrivateInferenceCopy.decode(fromJSON: TCPrivateInference.copyJSON() ?? ""))
        let refused = PrivateAISwitchCard.stateLabel(
            state: PrivateInferenceState(label: "port_in_use", port: nil), copy: copy, calls: Self.coreCalls)
        XCTAssertEqual(refused.status, .outside)
        XCTAssertEqual(refused.line, TCPrivateInference.stateLine(state: "port_in_use"))
        let unreported = PrivateAISwitchCard.stateLabel(
            state: PrivateInferenceState(label: "", port: nil), copy: copy, calls: Self.coreCalls)
        XCTAssertNotEqual(unreported.status, .on)
        XCTAssertFalse(unreported.line.isEmpty)
        let silent = PrivateInferenceCalls(
            stateLine: { _ in nil }, stateTone: { _ in 0 }, servingLine: { _ in nil },
            shouldOffer: { _, _ in false }, quitNeedsNotice: { _, _ in false })
        let unknown = PrivateAISwitchCard.stateLabel(
            state: PrivateInferenceState(label: "", port: nil), copy: copy, calls: silent)
        XCTAssertEqual(unknown.line, copy.stateUnknown)
        XCTAssertNotEqual(unknown.status, .on)
    }

    /// A reply the daemon gave but the core's rule refused is not taken:
    /// the refusal shows and the switch is what the re-read says.
    func test_aReplyTheRuleRefusesIsNotTaken() async throws {
        let client = SampleDaemonClient(.normalDay)
        let store = InferenceStore(client: client)
        await store.load()
        let before = try XCTUnwrap(store.privateAI)
        let asked = !(before.on ?? false)
        await store.setPrivateAI(on: asked, unconfirmed: "refused") { _, _, _ in false }
        XCTAssertEqual(store.privateAIRefusal, "refused")
        XCTAssertFalse(store.privateAIBusy)
        let reread = try await client.privateAI()
        XCTAssertEqual(store.privateAI, reread)
        XCTAssertNil(store.failures["set_private_ai"])
    }

    /// A write that threw is recorded by method.
    func test_aThrownWriteIsRecorded() async {
        let store = InferenceStore(client: SampleDaemonClient(.coreDown))
        await store.setPrivateAI(on: true, unconfirmed: "refused")
        XCTAssertEqual(store.failures["set_private_ai"], .unreachable)
    }

    /// A read that started before a confirmed write never undoes it.
    func test_aReadOlderThanAWriteDoesNotLand() async {
        let store = InferenceStore(client: SampleDaemonClient(.normalDay))
        let stale = DaemonData.PrivateAISwitch(on: true, offerSeen: true, state: nil)
        let startedAt = store.beginPrivateAIRead()
        await store.setPrivateAI(on: false, unconfirmed: "refused")
        XCTAssertEqual(store.privateAI?.on, false)
        store.landPrivateAIRead(stale, startedAt: startedAt)
        XCTAssertEqual(store.privateAI?.on, false, "a read from before the write drew over it")
        store.landPrivateAIRead(stale, startedAt: store.beginPrivateAIRead())
        XCTAssertEqual(store.privateAI?.on, true, "a read after the write lands")
        store.landPrivateAIRead(nil, startedAt: store.beginPrivateAIRead())
        XCTAssertEqual(store.privateAI?.on, true, "a failed read keeps the last value")
    }

    func test_theStoreWritesThroughTheDataContract() throws {
        let store = try Self.text("Views/Monitor/InferenceStore.swift")
        for needle in ["$0.privateAI()", "client.setPrivateAI(on: on)", "check: (Bool?, Bool?, Bool?) -> Bool = TCPrivateInference.writeConfirmed",
                       "Self.confirmed(reply, requested: on, check: check)",
                       "privateAIRefusal = unconfirmed", "async let privateAI: Void = loadPrivateAI()"] {
            XCTAssertTrue(store.contains(needle), "InferenceStore.swift lacks \(needle)")
        }
    }

    /// Sign-in keeps every decision the core makes for it, its four writes,
    /// its poll and its busy gate, and the balance and funding rows it hosts.
    func test_signInKeepsItsDecisionsAndItsPoll() throws {
        let source = try Self.text("Views/CredentialSection.swift")
        for needle in ["CredentialSurface.tone(", "CredentialSurface.action(", "CredentialSurface.stateLine(",
                       "CredentialSurface.actionExplains(", "CredentialSurface.actionLabel(", "BalanceSurface.actionToDraw(",
                       "model.startNearAiCredential()",
                       "model.cancelNearAiCredential()", "model.forgetNearAiCredential()", "model.migrateNearAiCredential()",
                       "model.credentialBusy",
                       "actionButton(balanceAction)"] {
            XCTAssertTrue(source.contains(needle), "CredentialSection.swift lacks \(needle)")
        }
        // No provider chooser and no wallet notice: the login is chosen on
        // the daemon's browser page (owner, 2026-11-02).
        for gone in ["providerOptions", "credentialWalletNotice", "credentialProviderLabel", "GlassPicker(",
                     "startNearAiCredential(provider:"] {
            XCTAssertFalse(source.contains(gone), "CredentialSection.swift still has \(gone)")
        }
        // The balance and funding are their own panels (#1146), never a
        // second copy inside the credential card.
        XCTAssertFalse(source.contains("BalanceRow("), "the balance is its own panel")
        XCTAssertFalse(source.contains("FundingRow("), "the funding is its own panel")
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        // Each card under its icon (owner, 2026-10-10); the billing card
        // draws its own.
        for needle in ["PrivateAIBalanceCard(copy: copy)",
                       "BalanceRow(copy: copy)", "action: { model.refreshNearAiBalanceFromButton() })",
                       "systemImage: \"dollarsign.circle\"", "systemImage: \"gearshape\""] {
            XCTAssertTrue(account.contains(needle), "InferenceAccount.swift lacks \(needle)")
        }
        for file in ["Views/CredentialSection.swift", "Views/BalanceRow.swift", "Views/FundingRow.swift", "Views/NearAiJoinView.swift"] {
            try LegacySymbols.assertClean(file)
        }
    }

    /// The card's state is the core's tone on a worded glass label, it
    /// draws no provider chooser (the daemon's browser page offers the
    /// logins), and no control is drawn without words.
    func test_signInDrawsTheToneWithWordsAndNoChooser() throws {
        let source = try Self.text("Views/CredentialSection.swift")
        XCTAssertFalse(source.contains("GlassPicker("), "the card draws a provider chooser again")
        XCTAssertFalse(source.contains("selection.wrappedValue"), "the card holds a provider choice again")
        for needle in ["GlassStatusLabel(\n                CredentialSurface.stateLine(status, copy: copy, calls: model.credentialCalls),\n                status: PrivateInferenceIndicator.status(tone))",
                       ".buttonStyle(GlassButtonStyle(prominent && action == .obtain ? .primary : .glass))\n"
                           + "                .disabled(model.credentialBusy)",
                       ] {
            XCTAssertTrue(source.contains(needle), "CredentialSection.swift lacks \(needle)")
        }
        // The sign-in poll is the model's (#1535): it runs whichever view
        // started the sign-in, so the card owns no loop of its own.
        XCTAssertEqual(source.components(separatedBy: ".task(").count - 1, 0, "the card owns no poll")
        XCTAssertFalse(source.contains("pollInterval"))
        XCTAssertTrue(try Self.text("AppModel.swift").contains("credentialPollInterval"))
        XCTAssertFalse(source.contains("palette("), "the card reads the glass status, not the TC palette")
        let balance = try Self.text("Views/BalanceRow.swift")
        // The state is the card's subtitle, in words alone (Ron, 2026-11-05).
        XCTAssertFalse(balance.contains("GlassStatusLabel("))
        XCTAssertTrue(try Self.text("Views/Monitor/InferenceAccount.swift").contains(
            "subtitle: BalanceSurface.stateLine(model.balanceStatus, copy: copy, calls: model.balanceCalls)"))
        for needle in ["BalanceSurface.stateLine(status, copy: copy, calls: model.balanceCalls) == nil",
                       "BalanceSurface.showsFigures(status, calls: model.balanceCalls)"] {
            XCTAssertTrue(balance.contains(needle), "BalanceRow.swift lacks \(needle)")
        }
        XCTAssertFalse(balance.contains("Text(copy.balanceWhat)"))
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        XCTAssertFalse(account.contains("subtitle: [copy.balanceWhat]"))
        // Billing's card stays in Settings (#1638); the balance card carries
        // only its Add funds button (owner, 2026-10-27), after the balance.
        XCTAssertFalse(account.contains("FundingRow(copy: copy)"))
        let card = try XCTUnwrap(account.range(of: "struct PrivateAIBalanceCard: View {"))
        let cardSource = String(account[card.lowerBound...])
        let row = try XCTUnwrap(cardSource.range(of: "BalanceRow(copy: copy)"))
        let addFunds = try XCTUnwrap(cardSource.range(of: "FundingRow(copy: copy, style: .addFunds)"))
        XCTAssertLessThan(row.lowerBound, addFunds.lowerBound, "Add funds follows the balance")
        let settings = try Self.text("Views/Settings/PrivateAISection.swift")
        XCTAssertEqual(settings.components(separatedBy: "FundingRow(copy: copy)").count - 1, 1)
        XCTAssertFalse(balance.contains("Button("), "the balance's sign-in is the credential card's, never a second one")
        XCTAssertFalse(balance.contains("palette("), "the balance reads the glass status, not the TC palette")
        let funding = try Self.text("Views/FundingRow.swift")
        for needle in ["?? status?.view.message ?? copy.fundingUnavailable",
                       "NearAiSignInOffer.billingOffers(",
                       "state: status?.state, failed: model.nearAiSignInFailed)", "Task { await model.signInToNearAI() }", "info: copy.fundingWhat,",
                       "GlassIconCard(\n            systemImage: \"creditcard\", title: copy.fundingTitle,",
                       "Text(status?.destination == nil ? copy.fundingRefresh : copy.fundingManage)",
                       ".disabled(model.credentialBusy || (model.nearAiSigningIn && !model.canRestartNearAiBrowserSignIn)",
                       ".onReceive(model.$credentialBusy.removeDuplicates().dropFirst())",
                       ".onReceive(model.$credentialStatus.map(\\.sessionState).removeDuplicates().dropFirst())"] {
            XCTAssertTrue(funding.contains(needle), "FundingRow.swift lacks \(needle)")
        }
    }

    /// The commons field is drawn only under its own word, and Join only
    /// beside that field: with the wallet copy absent there is neither, so
    /// no dead control and no value sent from a field nobody can see.
    func test_theCommonsFieldIsNeverWordless() throws {
        let source = try Self.text("Views/NearAiJoinView.swift")
        XCTAssertTrue(source.contains("let commonsLabel = model.witnessCopy?.wallet?.commons\n"))
        XCTAssertTrue(source.contains("if let commonsLabel {\n"
            + "                        GlassTextField(commonsLabel, text: $commons)"))
        XCTAssertTrue(source.contains("} else if signedIn {\n"
            + "                        if commonsLabel != nil {\n"
            + "                            Button(copy.nearAiEnrollAction) { join() }"))
        XCTAssertEqual(source.components(separatedBy: "wallet?.commons").count - 1, 1,
                       "the field and Join read one word")
        XCTAssertFalse(source.contains("wallet?.commons ?? \"\""), "an absent word must not draw an unlabelled field")
    }

    /// Every Private AI dot takes one rule (owner, 2026-10-29): the tab,
    /// the map, the heading and the menu bar paint one state one colour.
    func test_theDotReadsTheIndicator() throws {
        let window = try Self.text("Views/MonitorWindowView.swift")
        XCTAssertTrue(window.contains("return PrivateInferenceIndicator.dot(state, calls: calls)"))
        XCTAssertFalse(window.contains("PrivateInferenceSurface.tone("),
                       "the tab's dot reads the listener tone table again, not the heading's")
        let expected: [(PrivateInferenceTone, GlassStatus)] = [
            (.clear, .on), (.attention, .ask), (.refused, .outside), (.neutral, .off), (.held, .off),
        ]
        for (tone, status) in expected {
            XCTAssertEqual(PrivateInferenceIndicator.status(tone), status, "\(tone)")
            XCTAssertEqual(MenuPanelStatus.privateAIDot(tone), status, "\(tone)")
        }
        let inspector = try Self.text("Views/Monitor/InferenceViews.swift")
        XCTAssertTrue(inspector.contains(
            "Self.statusRow(store.privateAI?.state, copy: copy, calls: model.privateInferenceCalls)"))
        XCTAssertTrue(inspector.contains("MenuPanelStatus.privateAIDot(menu.tone)"))
        XCTAssertFalse(inspector.contains("PrivateInferenceSurface.tone("),
                       "the Status row reads a second tone table")
    }

    /// No write without the preview, and a first connect asks the exposure
    /// question first; dismissing either sheet is saying no.
    func test_connectingAToolKeepsBothQuestions() throws {
        let source = try Self.text("Views/HarnessListView.swift")
        for needle in ["model.beginHarnessAction(id: row.id, action: action)", "model.answerHarnessExposure(accepted: false)",
                       "model.answerHarnessExposure(accepted: true)", "model.cancelHarnessPreview()", "model.confirmHarnessPreview()",
                       "HarnessSurface.canCommit(", "HarnessSurface.outcomeSentence(", "HarnessSurface.occupiedSentence(",
                       "CredentialSurface.harnessNotice(", "HarnessSurface.spendSentence(", "copy.harnessesSpendScope",
                       "copy.harnessesNoneFound", "copy.offerExposure", ".cancel(copy.offerDecline)", "model.harnessBusy"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
        XCTAssertFalse(source.contains("copy.offerAskedOnce"), "the asked-once sentence is false on this surface")
        try LegacySymbols.assertClean("Views/HarnessListView.swift")
    }

    /// Both sheets hang off the section's always-present stack, are shown
    /// exactly while the model holds their question, and dismissing one is
    /// its no. Deleting the exposure sheet would leave every call above in
    /// the file and connect with no question asked; these pins catch it.
    func test_bothSheetsArePresentedFromTheAlwaysPresentStack() throws {
        let source = try Self.text("Views/HarnessListView.swift")
        for needle in ["            }\n        }\n"
                           + "        // Glass modals over the whole window, not stock sheets.\n"
                           + "        .glassModal(isPresented: exposureBinding) {\n"
                           + "            HarnessExposureSheet(copy: copy)\n"
                           + "        }\n"
                           + "        .glassModal(isPresented: previewBinding) {\n"
                           + "            if let plan = model.harnessPreview {\n"
                           + "                HarnessPreviewSheet(plan: plan, copy: copy)\n",
                       "get: { model.harnessExposureRequest != nil },\n"
                           + "            set: { if !$0 { model.answerHarnessExposure(accepted: false) } })",
                       "get: { model.harnessPreview != nil },\n"
                           + "            set: { if !$0 { model.cancelHarnessPreview() } })"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
        XCTAssertEqual(source.components(separatedBy: ".glassModal(").count - 1, 3,
                       "exactly the two questions and Connect all's preview")
        XCTAssertTrue(source.contains("get: { model.harnessBatchPreview != nil },\n"
                                      + "            set: { if !$0 { model.cancelHarnessBatchPreview() } })"))
        XCTAssertFalse(source.contains(".sheet("), "both questions are glass modals")
        XCTAssertFalse(source.contains(".task(") || source.contains(".onAppear") || source.contains(".onReceive("),
                       "the list is refreshed by the model, not by a view that may not be drawn")
    }

    /// Each sheet's words are the core's, verbatim and in full; every
    /// answer keeps its keyboard role and its busy gate; Confirm exists
    /// only for a committable plan.
    func test_theSheetsCarryTheCoresWordsAndEveryGate() throws {
        let source = try Self.text("Views/HarnessListView.swift")
        // The exposure body is pinned whole, in order, in
        // `test_theExposureBodyAndTheToolDetailsArePinnedWhole`.
        // Decline and Cancel are the modal's cancel (Escape); Accept and
        // Confirm are its default (Return) and wait on busy.
        for needle in [".cancel(copy.offerDecline) { model.answerHarnessExposure(accepted: false) },\n",
                       "GlassModalAction(copy.offerAccept, isDefault: true, isEnabled: !model.harnessBusy) {\n"
                           + "                    model.answerHarnessExposure(accepted: true)\n",
                       "onCancel: { model.answerHarnessExposure(accepted: false) }",
                       "title: copy.harnessPreviewTitle, width: .narrow, actions: actions, busy: model.harnessBusy,\n",
                       ".cancel(copy.harnessPreviewCancel) { model.cancelHarnessPreview() },\n",
                       "onCancel: { model.cancelHarnessPreview() }",
                       "if HarnessSurface.canCommit(plan, calls: model.harnessCalls) {\n"
                           + "            actions.append(GlassModalAction(\n"
                           + "                copy.harnessPreviewConfirm, isDefault: true, isEnabled: !model.harnessBusy\n"
                           + "            ) { model.confirmHarnessPreview() })\n",
                       "if !plan.occupied.isEmpty {\n"
                           + "                Text(HarnessSurface.occupiedSentence(copy: copy))",
                       "ForEach(Array(plan.changes.enumerated()), id: \\.offset) { _, change in\n"
                           + "                Text(change)",
                       "GlassModalBody { details }", "GlassModalBody { question }"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
        XCTAssertEqual(source.components(separatedBy: "width: .narrow").count - 1, 3, "every modal keeps one width")
        XCTAssertEqual(source.components(separatedBy: "Button(").count - 1, 2,
                       "the row's action and Connect all, and nothing that would take a slot over")
        XCTAssertEqual(source.components(separatedBy: "GlassModalAction(").count - 1, 3, "the three answers that act")
    }

    /// Connect all (owner request 2026-12-21) is offered only for two or
    /// more tools still to connect, asks the exposure question like one
    /// row's Connect, and shows every change before any is made: its Apply
    /// exists only while a plan is committable.
    func test_connectAllShowsEveryChangeBeforeMakingAny() throws {
        XCTAssertFalse(AppModel.offersConnectAll([]))
        XCTAssertFalse(AppModel.offersConnectAll(["claude"]))
        XCTAssertTrue(AppModel.offersConnectAll(["claude", "codex"]))
        let source = try Self.text("Views/HarnessListView.swift")
        for needle in ["let connectAll = AppModel.connectAllIDs(visibleHarnesses, calls: model.harnessCalls)\n"
                           + "                if AppModel.offersConnectAll(connectAll) {\n"
                           + "                    Button(copy.harnessConnectAll) {\n"
                           + "                        model.beginHarnessConnectAll(ids: connectAll)\n",
                       "title: copy.harnessPreviewAllTitle, width: .narrow, actions: actions, busy: model.harnessBusy,\n",
                       ".cancel(copy.harnessPreviewCancel) { model.cancelHarnessBatchPreview() },\n",
                       "if plans.contains(where: { HarnessSurface.canCommit($0, calls: model.harnessCalls) }) {\n"
                           + "            actions.append(GlassModalAction(\n"
                           + "                copy.harnessPreviewConfirm, isDefault: true, isEnabled: !model.harnessBusy\n"
                           + "            ) { model.confirmHarnessBatchPreview() })\n"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
        let appModel = try Self.text("AppModel.swift")
        for needle in ["harnessExposureRequest = HarnessRequest(id: first, action: .connect, batch: ids)",
                       "rows.filter { HarnessSurface.action($0, calls: calls) == .connect }.map(\\.id)",
                       "let planIDs = plans.filter { HarnessSurface.canCommit($0, calls: harnessCalls) }.compactMap(\\.planID)"] {
            XCTAssertTrue(appModel.contains(needle), "AppModel.swift lacks \(needle)")
        }
    }

    /// P24: #1146's tool row. Flat, ruled off by a hairline, no icon tile
    /// and no inner card; the state in the core's words as plain text in
    /// the left column; the settings file inline; Connect a neutral glass
    /// button and Disconnect the outside one; the action carries the tool's
    /// name and waits on busy.
    func test_aToolRowDrawsItsStateInWordsAndOneAction() throws {
        let source = try Self.text("Views/HarnessListView.swift")
        for needle in ["if titled {\n                GlassSectionRule(copy.harnessesTitle)",
                       "Text(row.connected ? copy.harnessCaptionConnected : copy.harnessCaptionNotConnected)",
                       "Button(HarnessSurface.actionLabel(action, copy: copy)) {\n"
                           + "                model.beginHarnessAction(id: row.id, action: action)\n"
                           + "            }\n"
                           + "            .buttonStyle(GlassButtonStyle(action == .connect ? .glass : .destructive))\n"
                           + "            .accessibilityLabel(Text(row.name) + Text(verbatim: \": \") + Text(HarnessSurface.actionLabel(action, copy: copy)))\n"
                           + "            .disabled(model.harnessBusy)\n",
                       ".padding(.vertical, 15)",
                       ".overlay(alignment: .bottom) { GlassHairline(GlassColor.hairline) }",
                       "HarnessSurface.restartSentence(row, state: state, copy: copy)",
                       "HarnessSurface.lastCallSentence(row, calls: model.harnessCalls)",
                       "HarnessSurface.rowSentence(\n                row, copy: copy, calls: model.harnessCalls)",
                       ".glassType(GlassTokens.TypeScale.mono)"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
        let row = try XCTUnwrap(source.range(of: "private struct HarnessRowView"))
        let rowEnd = try XCTUnwrap(source.range(of: "/// The change, before it is made."))
        let rowBody = String(source[row.lowerBound..<rowEnd.lowerBound])
        XCTAssertFalse(rowBody.contains("GlassCard("), "each tool is a nested card again")
        XCTAssertFalse(rowBody.contains("GlassToolTile("), "the row carries an icon tile again")
        XCTAssertFalse(rowBody.contains("GlassExpander("), "the settings file is behind an expander again")
        XCTAssertFalse(rowBody.contains(".primary"), "Connect is a filled primary again")
        XCTAssertFalse(source.contains("palette("), "the row reads the glass status, not the TC palette")
        XCTAssertEqual(source.components(separatedBy: "GlassStatusLabel(").count - 1, 0, "the state is plain words, no dot")
        // One mapping: the artwork lives here and the map forwards to it.
        XCTAssertFalse(source.contains("FlowMapScene"), "the list must not read the flow map's copy of the art")
        let map = try Self.text("Views/Monitor/FlowMapScene.swift")
        XCTAssertTrue(map.contains("static func glassTool(harness id: String) -> GlassTool? {\n"
            + "        HarnessToolArt.tool(harness: id)\n    }"), "one mapping, forwarded")
        XCTAssertEqual(HarnessToolArt.tool(harness: "claude"), .claudeCode)
        XCTAssertNil(HarnessToolArt.tool(harness: "something-new"))
    }

    /// Fail closed: only a call that arrived reads as working, a state a
    /// later daemon grows is unknown, and a list nobody answered draws the
    /// core's unknown word, never "none found".
    func test_aToolNeverReadsAsWorkingWithoutACall() throws {
        XCTAssertEqual(PrivateInferenceIndicator.status(HarnessSurface.tone(.answering)), .on)
        for state in [HarnessState.unknown, .notConnected, .connectedNoCalls, .activityShared] {
            XCTAssertNotEqual(PrivateInferenceIndicator.status(HarnessSurface.tone(state)), .on,
                              "\(state) must never read as working")
        }
        XCTAssertEqual(HarnessState.fromABI(999), .unknown)
        let source = try Self.text("Views/HarnessListView.swift")
        XCTAssertTrue(source.contains("if model.harnesses == HarnessList.none {\n"
            + "                RouteDisclosureUnreadableGlassLine(line: nil)\n"
            + "            } else if visibleHarnesses.isEmpty {\n"
            + "                Text(copy.harnessesNoneFound)"),
                      "an unanswered list must not read as an empty one")
    }

    /// The tab carries the account cards; the switch, sign-in and the
    /// tools are the Private AI section of Settings' (owner, 2026-10-10),
    /// which the tab's foot card opens.
    func test_theMainPaneCarriesTheAccountTheSwitchAndTheTools() throws {
        let views = try Self.text("Views/Monitor/InferenceViews.swift")
        XCTAssertTrue(views.contains("InferenceAccountSection(store: store, onOpenSettings: onOpenSettings)"))
        for needle in ["case .needsRoots", "OnboardingCoordinatorView(startAt: .tools, takesInvites: false, onComplete: {})", "case .refused(let",
                       "GlassHealthBanner(banner:", "model.refreshAll()"] {
            XCTAssertTrue(views.contains(needle), "InferenceViews.swift lacks \(needle)")
        }
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        for needle in ["credential: AnyView(CredentialSection(\n                        copy: copy, prominent: true, titled: false, placement: .signInShortcut)))",
                       "HarnessListSection(copy: copy, titled: false)",
                       "PrivateAISwitchCard(", "store.setPrivateAI(on:", "copy.writeUnconfirmed", "model.refreshSettings()",
                       "store.privateAI?.on", "model.privateInferenceCopy"] {
            XCTAssertTrue(account.contains(needle), "InferenceAccount.swift lacks \(needle)")
        }
        XCTAssertFalse(account.contains("applyPrivateInference("), "the glass switch writes through the data contract")
        let settings = try Self.text("Views/Settings/PrivateAISection.swift")
        XCTAssertTrue(settings.contains("PrivateAISettingsPanels(store: store)"), "Settings draws the tools and the connection")
        let window = try Self.text("Views/MonitorWindowView.swift")
        XCTAssertTrue(window.contains("navigation.requestSettings(at: .privateAI)"), "the foot card opens Private AI in Settings")
    }

    /// P24, as the owner revised it on 2026-10-09, 2026-10-10, 2026-10-12
    /// and 2026-10-19: the page leads with the Private AI switch (it was the
    /// status row), then the managed cards, then the calls, then balance
    /// and last the card that opens Settings. Billing lives in Settings. The offer and
    /// the NEAR AI sign-in are popover notices over the tab, not cards in
    /// it (`MonitorNotices`). No subtitle on the main pane (the inspector summary
    /// draws it, owner 2026-10-27) and no Inference access / Runtime
    /// pair. The "Standard settings" heading, the tools, the switch and
    /// sign-in are the Settings panels', in that order; the managed cards
    /// (no #1146 panel, O3) are never under that heading: it says
    /// everything below it changes standard sessions, and the managed cards
    /// do not.
    func test_theMainPaneFollowsThePrivateAIPageOrder() throws {
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        XCTAssertFalse(account.contains("Text(copy.subtitle)"), "the main pane draws the subtitle again; it belongs to the inspector summary")
        XCTAssertFalse(account.contains("PrivateAIStatCard("), "the Inference access / Runtime pair is drawn again")
        let order = ["PrivateAISettingsLinkCard(copy: copy, onOpen: onOpenSettings)",
                     "struct InferenceBalanceSection", "PrivateAIBalanceCard(copy: copy)",
                     "struct PrivateAISettingsPanels", "ManagedGlobalSettingsHeader()",
                     "eyebrow: copy.panelToolsEyebrow, title: copy.harnessesTitle,",
                     "HarnessListSection(copy: copy, titled: false)", "PrivateAISwitchCard(",
                     "credential: AnyView(CredentialSection(\n                        copy: copy, prominent: true, titled: false, placement: .signInShortcut)))"]
        var cursor = account.startIndex
        for needle in order {
            let found = try XCTUnwrap(account.range(of: needle, range: cursor..<account.endIndex),
                                      "InferenceAccount.swift lacks \(needle) after the one before it")
            cursor = found.upperBound
        }
        let views = try Self.text("Views/Monitor/InferenceViews.swift")
        // The status is a static dot and the core's sentence, not a
        // switch (owner, 2026-10-19).
        let toggle = try XCTUnwrap(views.range(of: "                PrivateAIInspectorView(store: store)\n"))
        XCTAssertFalse(views.contains("PrivateAIToggleRow"), "the status is a switch again")
        let managed = try XCTUnwrap(views.range(of: "                ManagedSessionsSection()\n"))
        let calls = try XCTUnwrap(views.range(of: "                ledgerSections\n"))
        let page = try XCTUnwrap(views.range(of: "InferenceAccountSection(store: store, onOpenSettings: onOpenSettings)"))
        let balance = try XCTUnwrap(views.range(of: "                InferenceBalanceSection()\n"))
        // The step-by-step card leads, then the status, then the managed
        // cards with the tool buttons, then the calls, then the balance
        // with billing under it (product owner, 2026-10-28).
        let scroll = try XCTUnwrap(views.range(of: "        ScrollView {\n"))
        let guide = try XCTUnwrap(views.range(of: "                PrivateAIGuideCard()\n"))
        XCTAssertLessThan(scroll.lowerBound, guide.lowerBound)
        XCTAssertLessThan(guide.lowerBound, toggle.lowerBound, "the step-by-step card leads the page")
        XCTAssertLessThan(toggle.lowerBound, managed.lowerBound, "the status follows the steps")
        XCTAssertLessThan(managed.lowerBound, calls.lowerBound, "the tool buttons sit under the status")
        XCTAssertLessThan(calls.lowerBound, balance.lowerBound, "the balance follows the calls")
        XCTAssertLessThan(balance.lowerBound, page.lowerBound, "the account cards follow the balance")
        XCTAssertFalse(views.contains("InspectorPrompts("), "the prompts are drawn inline again")
        // The balance card is the account section's alone.
        XCTAssertEqual(views.components(separatedBy: "PrivateAIBalanceCard(").count - 1, 0, "the balance card is drawn twice")
        XCTAssertEqual(views.components(separatedBy: "ManagedSessionsSection()").count - 1, 1)
        XCTAssertFalse(account.contains("ManagedSessionsSection()"),
                       "the managed cards are drawn after the calls, or under the global heading")
        XCTAssertFalse(views.contains("ManagedGlobalSettingsHeader()"), "the global heading sits over the tools it names")
    }

    /// Each refresh icon is named for assistive tech in the core's words
    /// ("Refresh saved accounts"), never by joining "Refresh" to a title
    /// in Swift.
    func test_eachRefreshIconIsNamedInTheCoresWords() throws {
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        let panel = try Self.text("Views/PrivateInferenceView.swift")
        let managed = try Self.text("Views/ManagedSessionsView.swift")
        for source in [account, panel, managed] {
            XCTAssertFalse(source.contains("refreshName"), "a refresh name is joined in Swift again")
        }
        XCTAssertTrue(account.contains("refresh: copy.panelToolsRefreshAccessibility"))
        XCTAssertTrue(account.contains("copy.panelBalanceRefreshAccessibility,"))
        XCTAssertTrue(panel.contains("refresh: copy.panelConnectionRefreshAccessibility"))
        // The saved accounts card, and its re-read icon, are gone from the
        // Private AI tab (owner, 2026-10-19: not Private AI sessions).
        XCTAssertFalse(managed.contains("model.managedText(\"accounts_refresh_accessibility\")"))
    }

    /// The Runtime tile reads the listener's report, as the core's
    /// `runtime_word` does: every running label is on, only `off` is off, and
    /// an unreported or unfamiliar label is unknown, never off.
    func test_theRuntimeTileNeverReadsAnUnknownStateAsOff() throws {
        let copy = try XCTUnwrap(PrivateInferenceCopy.decode(fromJSON: TCPrivateInference.copyJSON() ?? ""))
        func word(_ label: String?) -> String {
            InferenceAccountSection.runtimeWord(label.map { .init(state: $0, port: nil) }, copy: copy)
        }
        XCTAssertEqual(word("off"), copy.runtimeOff)
        for label in ["running", "running_no_backends", "running_answered_elsewhere", "running_destination_unknown"] {
            XCTAssertEqual(word(label), copy.runtimeOn, label)
        }
        XCTAssertEqual(word("stopping"), copy.runtimeStopping)
        XCTAssertEqual(word("running_elsewhere"), copy.runtimeElsewhere)
        for label in ["port_in_use", "start_failed", "crashed"] {
            XCTAssertEqual(word(label), copy.runtimeNotRunning, label)
        }
        for label in [nil, "", "a_state_from_a_later_daemon"] {
            XCTAssertEqual(word(label), copy.runtimeUnknown, String(describing: label))
        }
        // Only a working tone may read as on.
        for label in ["port_in_use", "start_failed", "crashed", "off", "stopping", "running_elsewhere", ""] {
            XCTAssertNotEqual(word(label), copy.runtimeOn, label)
        }
    }

    /// P25, as the owner revised it on 2026-10-12 and 2026-10-27: the
    /// summary is the Status row, then the core's subtitle (the owner put
    /// the subtitle back on 2026-10-27, here and not on the main pane). The
    /// NEAR AI credential row, the Connected tools row, the connected / not
    /// connected pair and the unreadable ledger's lone Calls dash under
    /// them are gone.
    func test_theInspectorSummaryIsTheStatusRowAlone() throws {
        let views = try Self.text("Views/Monitor/InferenceViews.swift")
        // The status is the tab's heading row (owner, 2026-10-19): the
        // shared heading over the core's dot and sentence.
        XCTAssertTrue(views.contains("GlassTabHeading(copy.inspectorStatus) {"))
        // The core's subtitle sits under the Status row, once (owner, 2026-10-27).
        // Through `subtitle(_:state:)`, which adds the credit sentence only
        // while NEAR AI answers (2026-10-28).
        XCTAssertEqual(views.components(separatedBy: "Text(Self.subtitle(copy, state: store.privateAI?.state))").count - 1, 1,
                       "the inspector summary draws the core's subtitle once")
        // One word and the menu bar's dot, the full sentence as help and
        // hint (2026-10-28).
        XCTAssertTrue(views.contains("GlassChip(status.word, status: status.dot)"))
        XCTAssertTrue(views.contains(".help(status.sentence)"))
        XCTAssertTrue(views.contains(".accessibilityHint(status.sentence)"))
        XCTAssertEqual(views.components(separatedBy: "GlassTabHeading(").count - 1, 1,
                       "the summary draws a row besides Status")
        for needle in ["copy.inspectorCredential", "copy.inspectorConnectedTools", "copy.inspectorConnected,",
                       "copy.inspectorNotConnected", "copy.inspectorNone",
                       "GlassLegendCell(MonitorWords.calls, value: \"—\""] {
            XCTAssertFalse(views.contains(needle), "InferenceViews.swift draws \(needle) again")
        }
        // No title over the summary: the tab names it (owner, 2026-10-10).
        XCTAssertFalse(views.contains("copy.inspectorToolsConnected"), "the summary's sub-line is drawn again")
        // The ledger's own Calls / Verified / Priced totals stay.
        XCTAssertTrue(views.contains("GlassLegendCell(MonitorWords.calls, value: totals.calls.map(String.init) ?? \"—\", status: .shared)"))
        // P25: #1146's legend cell is a fixed 28pt pill on one line, so
        // "not connected" never wraps and grows past its neighbour.
        let containers = try String(
            contentsOf: GlassSurfaceRulesTests.root.deletingLastPathComponent()
                .appendingPathComponent("TCDesign/Components/Containers.swift"), encoding: .utf8)
        let cell = try XCTUnwrap(containers.range(of: "public struct GlassLegendCell"))
        let cellBody = String(containers[cell.lowerBound...].prefix(1800))
        XCTAssertTrue(cellBody.contains(".frame(height: GlassTokens.Size.controlLarge)"), "the cell grows with its label")
        XCTAssertFalse(cellBody.contains(".frame(minHeight: GlassTokens.Size.controlLarge)"))
        XCTAssertTrue(cellBody.contains(".lineLimit(1)"), "the label may wrap")
        XCTAssertEqual(GlassTokens.Size.controlLarge, 28)
    }

    /// The NEAR AI card's tools (owner, 2026-10-19): one button each, its
    /// logo and name, in a row at the card's foot that wraps rather than
    /// squeezing a button, each at its own width. The saved accounts card
    /// is gone from the tab.
    func test_theManagedActionsNeverBreakPerSyllable() throws {
        let source = try Self.text("Views/ManagedSessionsView.swift")
        for needle in ["HistoryFilterFlow(spacing: GlassTokens.Space.s3) {",
                       "ManagedToolButton(tool: tool) { start(tool) }",
                       "content: { AnyView(toolButtons(snapshot)) })"] {
            XCTAssertTrue(source.contains(needle), "ManagedSessionsView.swift lacks \(needle)")
        }
        XCTAssertFalse(source.contains("accountsCard"), "the saved accounts card is back on the tab")
        let explainer = try Self.text("Views/ManagedFolderExplainer.swift")
        let button = try XCTUnwrap(explainer.range(of: "struct ManagedToolButton: View {"))
        let body = String(explainer[button.upperBound...].prefix(900))
        XCTAssertTrue(body.contains(".fixedSize()"), "a tool button keeps its own width")
        XCTAssertTrue(body.contains("Text(ManagedWords.tool(tool, model: model) ?? \"\").lineLimit(1)"))
        XCTAssertTrue(body.contains(".accessibilityLabel(ManagedSurface.startKey(tool).map(model.managedText) ?? \"\")"))
    }

    /// The glass switch is the legacy card on the store: drawn only under
    /// the core's copy (no destination without its exposure sentence), its
    /// write refused in the core's decoded words (never nil), the model's
    /// settings re-read after, and its refusal dismissable.
    func test_theGlassSwitchIsTheCardOnTheStore() throws {
        let account = try Self.text("Views/Monitor/InferenceAccount.swift")
        for needle in ["        if let copy = model.privateInferenceCopy {\n"
                           + "            VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {\n",
                       "                PrivateAISwitchCard(\n",
                       "onRefresh: { refreshConnection() },",
                       "isOn: store.privateAI?.on,\n",
                       "state: InferenceAccountSection.surfaceState(store.privateAI?.state),\n",
                       "calls: model.privateInferenceCalls,\n",
                       "busy: store.privateAIBusy,\n",
                       "refusal: store.privateAIRefusal,\n",
                       "await store.setPrivateAI(on: on, unconfirmed: copy.writeUnconfirmed)\n"
                           + "                            model.refreshSettings()\n",
                       "onDismiss: { store.dismissPrivateAIRefusal() },"] {
            XCTAssertTrue(account.contains(needle), "InferenceAccount.swift lacks \(needle)")
        }
        XCTAssertFalse(account.contains("truncatingIfNeeded"), "a port out of range is unknown, never another port")
        XCTAssertEqual(account.components(separatedBy: "PrivateAISwitchCard(").count - 1, 1)
        try LegacySymbols.assertClean("Views/Monitor/InferenceAccount.swift")
        XCTAssertFalse(account.hasPrefix("#if DEBUG"), "the Monitor is the release default (R15)")
    }

    /// The daemon's listener report onto the card's state: the label as
    /// the daemon sent it, unreported as the empty label, and a port that
    /// is not a port as no port (truncating would name a wrong one).
    func test_theListenerReportConvertsWithoutInventingAPort() {
        let running = InferenceAccountSection.surfaceState(.init(state: "running", port: 4100))
        XCTAssertEqual(running, PrivateInferenceState(label: "running", port: 4100))
        XCTAssertEqual(InferenceAccountSection.surfaceState(.init(state: "running", port: 70_000)),
                       PrivateInferenceState(label: "running", port: nil))
        XCTAssertEqual(InferenceAccountSection.surfaceState(.init(state: "running", port: -1)),
                       PrivateInferenceState(label: "running", port: nil))
        XCTAssertEqual(InferenceAccountSection.surfaceState(.init(state: "port_in_use", port: nil)),
                       PrivateInferenceState(label: "port_in_use", port: nil))
        XCTAssertEqual(InferenceAccountSection.surfaceState(nil), PrivateInferenceState(label: "", port: nil))
    }

    /// The tab reads the daemon's startup as the legacy destination did:
    /// the first run's Tools step when folders are owed (outside the ledger's scroll,
    /// so it never nests one), a spinner while starting, the core's down
    /// title over the refusal's sentence, the ledger only while running;
    /// and the refresh sits on the always-present stack. The account, whose
    /// controls need the daemon, is drawn in the ledger, only while running.
    func test_theTabGatesOnTheDaemonsStartup() throws {
        let views = try Self.text("Views/Monitor/InferenceViews.swift")
        for needle in ["        VStack(alignment: .leading, spacing: 0) {\n"
                           + "            switch model.startup {\n"
                           + "            case .needsRoots:\n"
                           + "                // The first run's Tools step on its own stage, scaled down to\n"
                           + "                // fit the tab (`FirstRunStageFit`).\n"
                           + "                OnboardingCoordinatorView(startAt: .tools, takesInvites: false, onComplete: {})\n"
                           + "                    .frame(maxWidth: .infinity, maxHeight: .infinity)\n"
                           + "            case .starting:\n"
                           + "                SettingsAwaiting().frame(maxWidth: .infinity)\n"
                           + "            case .refused(let sentence):\n"
                           + "                GlassHealthBanner(banner: .init(\n"
                           + "                    title: TracesHealth.coreDownLine?.title ?? TracesHealth.unknownWord ?? \"\",\n"
                           + "                    detail: sentence, tone: .outside))\n"
                           + "            case .running:\n"
                           + "                ledger\n"
                           + "            }\n"
                           + "        }\n"
                           + "        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)\n"
                           + "        .onAppear { model.refreshAll() }\n",
                       // The account, the tools and the switch sit in the
                       // main pane above the ledger (owner ruling on #1241,
                       // after #1146's Private AI page), which is drawn only
                       // while the daemon runs.
                       "    private var ledger: some View {\n"
                           + "        ScrollView {\n"
                           + "            VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {\n",
                       "                InferenceAccountSection(store: store, onOpenSettings: onOpenSettings)\n"
                           + "            }\n"] {
            XCTAssertTrue(views.contains(needle), "InferenceViews.swift lacks \(needle)")
        }
        XCTAssertEqual(views.components(separatedBy: ".onAppear").count - 1, 1)
        XCTAssertEqual(views.components(separatedBy: "OnboardingCoordinatorView(").count - 1, 1)
        // The read-only tool cards are gone: the section's list is the one
        // with the connect action.
        XCTAssertFalse(views.contains("sentence(row)"), "the inspector draws one tools list, the section's")
        XCTAssertFalse(views.contains("TCCoreCopy.healthCopyJSON("), "the core-down words are decoded once, in TracesHealth")
    }

    /// The exposure sheet's paragraph runs whole, in order, inside its own
    /// sheet; and the tool's details hold its config path and its connect
    /// command, both selectable.
    func test_theExposureBodyAndTheToolDetailsArePinnedWhole() throws {
        let source = try Self.text("Views/HarnessListView.swift")
        for needle in ["GlassModalBody { question }",
                       "private var question: some View {\n"
                           + "        VStack(alignment: .leading, spacing: GlassTokens.Space.s6) {\n"
                           + "            Text(copy.offerWhat)\n"
                           + "                .glassType(GlassTokens.TypeScale.body)\n"
                           + "                .foregroundStyle(GlassColor.textPrimary)\n"
                           + "                .fixedSize(horizontal: false, vertical: true)\n"
                           + "            Text(copy.offerExposure)\n"
                           + "                .glassType(GlassTokens.TypeScale.body)\n"
                           + "                .foregroundStyle(GlassColor.textPrimary)\n"
                           + "                .fixedSize(horizontal: false, vertical: true)\n"
                           + "            Text(copy.offerNoRepoint)\n",
                       "if let path = row.configPath {\n"
                           + "                    Text(verbatim: path)\n"
                           + "                        .textSelection(.enabled)\n"
                           + "                }\n"
                           + "                Text(verbatim: row.connectCommand)\n"
                           + "                    .textSelection(.enabled)\n"] {
            XCTAssertTrue(source.contains(needle), "HarnessListView.swift lacks \(needle)")
        }
    }

    /// The credit sentence follows the subtitle only while NEAR AI answers
    /// calls; with NEAR AI not connected, calls use the tools' own accounts.
    func testTheSubtitleSaysCreditOnlyWhileNearAIAnswers() throws {
        let copy = try XCTUnwrap(PrivateInferenceCopy.decode(fromJSON: TCPrivateInference.copyJSON() ?? ""))
        let running = DaemonData.PrivateInferenceState(state: "running", port: 1)
        let elsewhere = DaemonData.PrivateInferenceState(state: "running_answered_elsewhere", port: 1)
        XCTAssertEqual(PrivateAIInspectorView.subtitle(copy, state: running), copy.subtitle + " " + copy.subtitleCredit)
        XCTAssertEqual(PrivateAIInspectorView.subtitle(copy, state: elsewhere), copy.subtitle)
        XCTAssertEqual(PrivateAIInspectorView.subtitle(copy, state: nil), copy.subtitle)
    }

    /// The step-by-step card explains and is not a button: no action, and
    /// no step link. It is the shared getting-started card (owner,
    /// 2026-11-02), each step a title over its line.
    func testTheGuideCardIsNotAButton() throws {
        let views = try String(contentsOf: URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/TraceCommonsApp/Views/Monitor/InferenceViews.swift"), encoding: .utf8)
        let guide = try XCTUnwrap(views.range(of: "struct PrivateAIGuideCard: View {"))
        let next = try XCTUnwrap(views.range(of: "struct PrivateAIInspectorView: View {"))
        let card = String(views[guide.lowerBound..<next.lowerBound])
        XCTAssertFalse(card.contains("action:"), "the guide card has no action")
        XCTAssertFalse(card.contains("link:"), "no step links anywhere")
        XCTAssertTrue(card.contains("GetStartedCard("))
        XCTAssertFalse(card.contains("GlassHeroCard("))
        XCTAssertTrue(card.contains("close: GetStartedCard.Close(label: MonitorWords.close) { closed = true },"))
        XCTAssertEqual(PrivateAIGuideCard.steps.map { $0.title },
                       ["guide_step_earn_title", "guide_step_start_title", "guide_step_use_title"])
        XCTAssertEqual(PrivateAIGuideCard.steps.map { $0.line }, ["guide_step_earn", "guide_step_start", "guide_step_use"])
    }

}
