import Foundation
import Testing
@testable import FreefallApp

@MainActor
@Test func theSecondModelIsOffUntilTurnedOnAndNeedsItsKey() {
    let suite = "ai.freefall.verifier"
    let d = UserDefaults(suiteName: suite)!
    d.removePersistentDomain(forName: suite)
    defer { d.removePersistentDomain(forName: suite) }
    let s = AppState(store: d)
    s.provider = "Anthropic"
    var saved = true
    var stops = 0
    s.keyIsSaved = { _ in saved }
    s.brainIsRunning = { true }
    s.stopOwnBrain = { _ in stops += 1 }
    #expect(s.verifierSpec == nil && !s.brainArguments.contains("--decider"))
    #expect(!s.keyAccountsForBrain.contains("OPENROUTER_API_KEY"))

    s.verifierOn = true
    #expect(stops == 1)  // the running brain restarts with it
    let spec = "structured:openrouter:" + AppState.defaultVerifier
    #expect(s.brainArguments.suffix(2) == ["--decider", spec])
    #expect(s.keyAccountsForBrain.filter { $0 == "OPENROUTER_API_KEY" }.count == 1)
    #expect(s.recipients(includeLive: false).contains("OpenRouter"))  // so the disclosure asks first
    s.verifierModel = " google/gemini-3.8-flash "
    #expect(s.verifierSpec == "structured:openrouter:google/gemini-3.8-flash")
    s.verifierModel = ""
    #expect(s.verifierSpec == spec)

    s.firstLook = true
    #expect(s.verifierSpec == nil)
    s.firstLook = false
    saved = false
    #expect(s.verifierSpec == nil && !s.keyAccountsForBrain.contains("OPENROUTER_API_KEY"))
    #expect(AppState(store: d).verifierOn)
}
