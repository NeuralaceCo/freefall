import Foundation
import FreefallCore
import Testing
@testable import FreefallApp

/// A line the user did not approve, or the safety check blocked, never comes
/// as a command: History keeps it as a failed step with the reason.
@MainActor @Suite struct RefusedLineTests {
    func state() -> AppState {
        let state = AppState(store: UserDefaults(suiteName: "refused.\(UUID().uuidString)")!)
        state.brainSession = "s1"
        state.tasks = [TaskRecord(id: "a", run: "s1/1", title: "collapse the bar", state: "active", started: Date(), mode: "drive")]
        return state
    }

    func event(_ json: String) throws -> SafetyEvent {
        try JSONDecoder().decode(SafetyEvent.self, from: Data(json.utf8))
    }

    @Test func theConfirmationWaitsTenSecondsByDefault() {
        #expect(state().countdown == 10)
    }

    @Test func aRefusedLineIsAFailedStepWithItsReason() throws {
        let s = state()
        s.lineRefused(try event(#"{"cmd_id":"c1","withdrawn":true,"line":"click 60 60","reason":"always asks: no element names it (not confirmed)"}"#))
        s.lineRefused(try event(#"{"cmd_id":"c2","withdrawn":true,"line":"press cmd+q","reason":"dangerous"}"#))
        s.lineRefused(try event(#"{"cmd_id":"c3","withdrawn":true}"#))  // only the overlay's business
        let steps = s.tasks[0].steps
        #expect(steps.map(\.line) == ["click 60 60", "press cmd+q"])
        #expect(steps.map(\.shown) == ["Not approved: no element names it", "Blocked: dangerous"])
        #expect(steps.allSatisfy { !$0.ok && $0.status == .failed })
        #expect(HistoryView.copyLog(s.tasks[0]).contains("Not approved: no element names it"))
    }

    @Test func refusedTypingNeverKeepsTheText() throws {
        let s = state()
        s.lineRefused(try event(#"{"cmd_id":"c1","withdrawn":true,"line":"type \"hunter2 x\"","reason":"the field \"hunter2 x\" (not confirmed)"}"#))
        let saved = String(decoding: try JSONEncoder().encode(s.tasks[0].persisted), as: UTF8.self) + HistoryView.copyLog(s.tasks[0])
        #expect(!saved.contains("hunter2"))
        #expect(saved.contains("Not approved"))
    }

    @Test func historySavedBeforeThisStillLoads() throws {
        let old = #"{"id":"c1","line":"click 1 2","text":"Clicked","status":"done","ok":true,"via":""}"#
        #expect(try JSONDecoder().decode(Step.self, from: Data(old.utf8)).shown == "Clicked")
    }
}
