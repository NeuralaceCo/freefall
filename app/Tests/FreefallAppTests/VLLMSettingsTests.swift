import Foundation
import Testing
@testable import FreefallApp
@testable import FreefallCore

@MainActor struct VLLMSettingsTests {
    @Test func endpointChangeReappliesAndRequiresConsentEvenForSameModel() throws {
        let state = onboardingState()
        var applied = 0
        state.applyBrainSettings = { applied += 1 }
        let first = try VLLMEndpoint("https://gpu.example/a/v1")
        let second = try VLLMEndpoint("https://gpu.example/b/v1")
        state.brainKeys = { accounts in accounts.contains(first.account) ? [first.account: "synthetic"] : [:] }
        state.useVLLM(first, model: "org/vision")
        let readFirst = state.launchKeys()
        #expect(!state.disclosureAccepted)
        #expect(state.notesRecipient?.contains(first.base) == true)
        state.consent.accept(state.shownRecipients)
        #expect(state.disclosureAccepted)
        state.useVLLM(second, model: "org/vision")
        #expect(applied == 2)
        #expect(!state.disclosureAccepted)
        #expect(state.shownRecipients.contains("the vLLM server at " + second.base))
        #expect(readFirst()[VLLMEndpoint.keyVariable] == "synthetic")
        #expect(state.launchKeys()()[VLLMEndpoint.keyVariable] == nil)
        let restored = AppState(store: state.defaults)
        #expect(restored.activeVLLM == second)
        #expect(restored.brainProviderSpec == "vllm:org/vision")
        state.firstLook = true
        #expect(state.activeVLLM == nil && state.launchKeys()().isEmpty)
        state.firstLook = false
        state.useVLLM(try VLLMEndpoint("http://127.0.0.1:8000"), model: "org/vision")
        #expect(state.notesRecipient == nil)
        #expect(state.disclosureAccepted)
    }
}
