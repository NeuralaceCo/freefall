import Foundation
import Testing
@testable import FreefallCore

struct VLLMEndpointTests {
    @Test func normalizesAndValidatesBase() throws {
        let remote = try VLLMEndpoint(" https://GPU.example:8443/ ")
        #expect(remote.base == "https://gpu.example:8443/v1")
        #expect(try remote == VLLMEndpoint("https://gpu.example:8443/v1/"))
        #expect(try VLLMEndpoint("https://gpu.example/gateway/v1/").base == "https://gpu.example/gateway/v1")
        #expect(try !VLLMEndpoint("http://[::1]:8000/v1").requiresLANConsent)
        #expect(try !VLLMEndpoint("http://localhost:8000").requiresLANConsent)
        #expect(try VLLMEndpoint("http://192.168.1.17:8000").requiresLANConsent)
        for bad in ["", "gpu.local", "ftp://gpu", "https://", "https://gpu:65536", "https://user:token@gpu",
                    "https://gpu/v1?key=x", "https://gpu/v1#secret", "https://gpu/v1/models", "http://gpu.example",
                    "http://127.0.0.1.example", "https://gpu/v1/chat/completions", "https://gpu/../v1"] {
            #expect(throws: VLLMEndpoint.Problem.self) { try VLLMEndpoint(bad) }
        }
        #expect(VLLMEndpoint.validModel("org/model:4b"))
        #expect(!VLLMEndpoint.validModel(""))
        #expect(!VLLMEndpoint.validModel("bad\nname"))
    }

    @Test func discoversModelsWithoutSendingScreenOrPrompts() async throws {
        let endpoint = try VLLMEndpoint("https://gpu.example/proxy/v1/")
        let models = try await endpoint.models(key: "test-key") { request in
            #expect(request.url?.absoluteString == "https://gpu.example/proxy/v1/models")
            #expect(request.httpMethod == "GET" && request.httpBody == nil)
            #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer test-key")
            return (Data(#"{"data":[{"id":"z"},{"id":"a/b"},{"id":"z"},{"id":""}]}"#.utf8), 200)
        }
        #expect(models == ["a/b", "z"])
        for status in [401, 403, 200, 302, 500] {
            do {
                _ = try await endpoint.models(key: nil) { request in
                    #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
                    return (Data("bad response".utf8), status)
                }
                Issue.record("Expected an error")
            } catch let error as VLLMEndpoint.Problem {
                #expect(error == ([401, 403].contains(status) ? .auth : .response))
            }
        }
    }

    @Test func explicitModelAndChildEnvironment() throws {
        let spec = BrainLaunch.spec(provider: "vLLM", model: "org/vision")
        #expect(spec == "vllm:org/vision")
        #expect(!ModelChoice.needsRealModel(provider: "vLLM", keySaved: { _ in false }))
        let cmd = try BrainLaunch.command(install: nil, bundlePath: "/App", uvCandidates: [], host: "127.0.0.1",
                                          port: 8765, providerSpec: spec, exists: { _ in true })
        #expect(Array(cmd.arguments.suffix(2)) == ["--provider", spec])
        let endpoint = try VLLMEndpoint("http://gpu.local:8000")
        let base = ["OPENAI_COMPATIBLE_API_KEY": "other", "FREEFALL_VLLM_BASE_URL": "https://old"]
        let env = BrainLaunch.childEnvironment(base: base, keys: [VLLMEndpoint.keyVariable: "test"], vllm: endpoint)
        #expect(env["FREEFALL_VLLM_BASE_URL"] == endpoint.base)
        #expect(env["FREEFALL_APP_VLLM_HTTP"] == endpoint.base)
        #expect(env["OPENAI_COMPATIBLE_API_KEY"] == nil)
        #expect(env[VLLMEndpoint.keyVariable] == "test")
        #expect(env["FREEFALL_ALLOW_CLEARTEXT_BASE_URL"] == nil)
        #expect(BrainLaunch.childEnvironment(base: env, keys: [:])["FREEFALL_APP_VLLM_HTTP"] == nil)
    }
}
