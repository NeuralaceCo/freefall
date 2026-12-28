import Foundation
import Testing
@testable import FreefallApp

@MainActor
@Test func safetyChecksAreOnUntilTheUserTurnsThemOffAndTheChoiceIsKept() {
    let suite = "ai.freefall.safety-checks"
    let d = UserDefaults(suiteName: suite)!
    d.removePersistentDomain(forName: suite)
    defer { d.removePersistentDomain(forName: suite) }
    let url = URL(string: "ws://127.0.0.1:1/v1/session")!
    let s = AppState(store: d)
    #expect(s.safetyChecks && s.sessionConfig(at: url).safetyChecks)
    s.safetyChecks = false
    #expect(!s.sessionConfig(at: url).safetyChecks)
    #expect(!AppState(store: d).safetyChecks)
}
