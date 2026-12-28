import FreefallCore
import Testing
@testable import FreefallApp

/// Regression (#759): onboarding's Configure manually list was its own
/// hard-coded copy and left out DeepSeek, so a built-in key provider could not
/// be set up there and its key and model fields never showed.

@MainActor
@Test func everyKeyProviderCanBeConfiguredManuallyInOnboarding() {
    let offered = Set(OnboardingView.manualProviders.map(\.value))
    for provider in BrainLaunch.providers where provider.keyAccount != nil {
        #expect(offered.contains(provider.name), "\(provider.name) is missing from Configure manually")
    }
}

@MainActor
@Test func configureManuallyOffersDeepSeek() {
    #expect(OnboardingView.manualProviders.contains { $0.value == "DeepSeek" && $0.title == "DeepSeek" })
}

@MainActor
@Test func onboardingVLLMWaitsForSaveAndDisclosesTheServer() async throws {
    // Its own store: it waits between steps, and another test's onboardingState() clears the shared one.
    let state = onboardingState(suite: "ai.freefall.app.onboarding-vllm-tests")
    state.agentAccounts = [.codex: .signedOut, .claude: .missing, .antigravity: .missing]
    var changes = 0
    state.applyBrainSettings = { changes += 1 }
    let original = state.providerSpec
    let initial = await spoken(.agent, state).map(\.label)
    #expect(initial.contains("Provider: vLLM"))
    OnboardingView(state: state).pick("vLLM")
    #expect(state.providerSpec == original && changes == 0)
    #expect(OnboardingView(state: state).primaryEnabled)
    #expect(!OnboardingView(state: state, editingVLLM: true).primaryEnabled)

    let endpoint = try VLLMEndpoint("https://gpu.example:8443/v1")
    state.useVLLM(endpoint, model: "org/vision")
    #expect(changes == 1 && !state.disclosureAccepted)
    let saved = await spoken(.agent, state).map(\.label)
    #expect(saved.contains("vLLM model: org/vision"))
    #expect(saved.contains("Edit vLLM"))
    #expect(saved.contains { $0.contains(endpoint.base) })
    #expect(!saved.contains("Check and save key"))
    #expect(state.disclosureText.contains(endpoint.base))

    state.useVLLM(try VLLMEndpoint("http://localhost:8000"), model: "vision")
    #expect(!state.disclosureText.contains(endpoint.base))
    #expect(state.disclosureAccepted)
}

@MainActor
@Test func everyManualChoiceIsAKnownProvider() {
    let known = Set(BrainLaunch.providers.map(\.name))
    for choice in OnboardingView.manualProviders {
        #expect(known.contains(choice.value), "\(choice.value) is not in BrainLaunch.providers")
    }
}
