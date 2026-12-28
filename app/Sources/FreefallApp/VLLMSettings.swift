import FreefallClient
import FreefallCore
import SwiftUI

extension AppState {
    var savedVLLM: VLLMEndpoint? {
        guard let base = defaults.string(forKey: "vllmBaseURL") else { return nil }
        return try? VLLMEndpoint(base)
    }

    var activeVLLM: VLLMEndpoint? { !firstLook && provider == "vLLM" ? savedVLLM : nil }

    /// Snapshot the account with the endpoint before the worker queue reads the Keychain.
    func launchKeys() -> () -> [String: String] {
        let accounts = brainAccounts
        let endpoint = activeVLLM
        let read = brainKeys
        return {
            var keys = read(accounts)
            if let endpoint { keys[VLLMEndpoint.keyVariable] = read([endpoint.account])[endpoint.account] }
            return keys
        }
    }

    func useVLLM(_ endpoint: VLLMEndpoint, model id: String) {
        defaults.set(endpoint.base, forKey: "vllmBaseURL")
        defaults.set(id, forKey: "vllmModel")
        model = id
        provider = "vLLM"
        applyBrainSettings()
    }
}

struct VLLMSettings: View {
    @ObservedObject var state: AppState
    let finish: () -> Void
    @ViewState private var address = ""
    @ViewState private var model = ""
    @ViewState private var key = ""
    @ViewState private var removeKey = false
    @ViewState private var allowHTTP = false
    @ViewState private var models: [String] = []
    @ViewState private var message = ""
    @ViewState private var check: UUID?

    init(state: AppState, finish: @escaping () -> Void) {
        self.state = state
        self.finish = finish
        _address = ViewState(initialValue: state.savedVLLM?.base ?? "")
        _model = ViewState(initialValue: state.defaults.string(forKey: "vllmModel") ?? "")
        _allowHTTP = ViewState(initialValue: state.savedVLLM?.requiresLANConsent == true)
    }

    private var endpoint: VLLMEndpoint? { try? VLLMEndpoint(address) }
    private var id: String { model.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var token: String { key.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var ready: Bool {
        guard let endpoint else { return false }
        return (!endpoint.requiresLANConsent || allowHTTP) && token.utf8.allSatisfy { (33...126).contains($0) }
    }

    var body: some View {
        Group {
            Text("Use a vision model. Freefall sends screenshots and task text to this server through the brain it starts on this Mac.")
                .font(T.callout).foregroundStyle(P.ink2)
            if !state.autoStartBrain || BrainLaunch.localEndpoint(state.brainURL) == nil {
                Text("An external brain uses its own model and keys. Enable automatic startup with a local brain URL to use these settings.")
                    .font(T.callout).foregroundStyle(P.hold)
            }
            LabeledContent("Endpoint") { TextField("Endpoint", text: Binding(get: { address }, set: { newValue in
                address = newValue
                key = ""
                removeKey = false
                allowHTTP = endpoint?.base == state.savedVLLM?.base
                resetCheck()
            }), prompt: Text("https://gpu.example.com/v1")).labelsHidden() }
            if let endpoint {
                if endpoint.requiresLANConsent {
                    Toggle("Allow unencrypted HTTP to \(endpoint.base). Anyone on this network could read your screenshots and API key.",
                           isOn: $allowHTTP)
                        .onChange(of: allowHTTP) { _, _ in resetCheck() }
                }
                if KeychainStore.has(account: endpoint.account) {
                    Toggle("Remove saved key on Save", isOn: $removeKey)
                        .onChange(of: removeKey) { _, _ in key = ""; resetCheck() }
                    if !removeKey { Text("Leave the key blank to keep the saved key.").font(T.callout) }
                }
            } else if !address.isEmpty {
                Text(addressProblem).font(T.callout).foregroundStyle(P.hold)
            }
            if !removeKey {
                LabeledContent("API key") { SecureField("API key", text: Binding(get: { key }, set: { key = $0; resetCheck() }),
                            prompt: Text("Optional · Stored in Keychain")).labelsHidden() }
            }
            LabeledContent("Model") {
                TextField("Model", text: $model, prompt: Text("Served model ID")).labelsHidden()
            }
            if !models.isEmpty {
                Menu("Select a model from this server") {
                    ForEach(models, id: \.self) { name in Button(name) { model = name } }
                }
            }
            HStack {
                Button("Test & Fetch Models") { fetch() }.disabled(!ready || check != nil)
                if check != nil { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancel") { load(); finish() }
                Button("Save") { save() }.disabled(!ready || !VLLMEndpoint.validModel(id))
            }
            if !message.isEmpty { Text(message).font(T.callout) }
            if !models.isEmpty && !id.isEmpty {
                Text(models.contains(id) ? "Model available." : "This ID was not listed. Check the model name.")
                    .font(T.callout).foregroundStyle(models.contains(id) ? P.landed : P.hold)
            }
        }
    }

    private var addressProblem: String {
        do { _ = try VLLMEndpoint(address); return "" } catch { return error.localizedDescription }
    }

    private func resetCheck() {
        check = nil
        models = []
        message = ""
    }

    private func load() {
        address = state.savedVLLM?.base ?? ""
        model = state.defaults.string(forKey: "vllmModel") ?? ""
        allowHTTP = state.savedVLLM?.requiresLANConsent == true
        key = ""
        removeKey = false
        resetCheck()
    }

    private func save() {
        guard let endpoint, ready, VLLMEndpoint.validModel(id) else { return }
        if removeKey {
            guard KeychainStore.delete(account: endpoint.account) else { message = "Could not delete key."; return }
        } else if !token.isEmpty {
            guard KeychainStore.save(token, account: endpoint.account) else { message = "Could not save key."; return }
        }
        state.useVLLM(endpoint, model: id)
        load()
        finish()
        message = "vLLM settings saved."
    }

    private func fetch() {
        guard let endpoint, ready else { return }
        let credential = removeKey ? nil : (token.isEmpty ? KeychainStore.read(account: endpoint.account) : token)
        let attempt = UUID()
        resetCheck()
        check = attempt
        Task { @MainActor in
            defer { if check == attempt { check = nil } }
            do {
                let ids = try await endpoint.models(key: credential)
                guard check == attempt else { return }
                models = ids
                message = ids.count == 1 ? "Connected. Found one model." : "Connected. Found \(ids.count) models."
                if id.isEmpty, ids.count == 1 { model = ids[0] }
            } catch {
                guard check == attempt else { return }
                message = (error as? VLLMEndpoint.Problem ?? .unavailable).rawValue
            }
        }
    }
}
