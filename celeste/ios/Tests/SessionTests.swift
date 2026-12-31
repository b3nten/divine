import XCTest
@testable import Celeste

final class SessionTests: XCTestCase {
    private let workspace = Workspace(id: 1, name: "Celeste", directory: "/project")

    func testSessionOpensPromotedMainInsteadOfFirstThread() throws {
        let session = SessionInfo(id: 3, workspace_id: 1, main_thread_id: 5, title: "Promoted")
        let threads = [UInt64(4), 5].map {
            ThreadInfo(id: $0, session_id: 3, title: "Thread", parent_thread_id: nil,
                       options: SessionOptions(provider: "host", model: "first"), permission: "write", approval: "ask")
        }
        XCTAssertEqual(try session.mainThread(in: threads)?.id, 5)
        XCTAssertThrowsError(try session.mainThread(in: []))
        let empty = SessionInfo(id: 4, workspace_id: 1, main_thread_id: nil, title: "New session")
        XCTAssertNil(try empty.mainThread(in: []))
    }

    func testSharedDefaultsReachTheCreateRequest() throws {
        let saved = try JSONDecoder().decode(Preferences.self, from: Data(#"""
        {"model":{"provider":"codex","model":"custom","reasoning":"high"},
         "worker":{"provider":"second","model":"helper","reasoning":1500},"favourites":[]}
        """#.utf8))
        let target = try saved.newThread(in: workspace, providers: [])
        guard case .create(let options, let permission, let approval) = target else {
            return XCTFail("Expected a new thread")
        }
        XCTAssertEqual(permission, "write")
        XCTAssertEqual(approval, "ask")
        let wire = WireSessionOptions(options)
        XCTAssertEqual(wire.model, "custom")
        XCTAssertEqual(wire.reasoning, .high)
        XCTAssertEqual(wire.worker, WireModelConfig(provider: "second", model: "helper", reasoning: .budget(1500)))
        XCTAssertEqual(wire.core(), options)
    }

    func testNoDefaultUsesUsableCatalogAndUnboundStartsInChat() throws {
        let prefs = Preferences(model: nil, worker: nil)
        let unbound = Workspace(id: 1, name: "Legacy", directory: nil)
        let catalog = [WireProviderInfo(id: "empty", models: []), WireProviderInfo(id: "host", models: ["first"])]
        XCTAssertEqual(try prefs.newThread(in: unbound, providers: catalog),
                       .create(SessionOptions(provider: "host", model: "first"), permission: "chat", approval: "ask"))
        XCTAssertThrowsError(try prefs.newThread(in: unbound, providers: []))
    }

    func testSharedFavoritesKeepReasoningAndOnlyDeduplicateWithinProvider() throws {
        let saved = try JSONDecoder().decode(Preferences.self, from: Data(#"""
        {"favourites":[{"provider":"second","model":"custom","reasoning":2400},
                       {"provider":"first","model":"same","reasoning":"high"}]}
        """#.utf8))
        let favorites = try XCTUnwrap(saved.favourites)
        let catalog = [WireProviderInfo(id: "first", models: ["same", "extra"]),
                       WireProviderInfo(id: "second", models: ["same"])]
        let choices = ModelChoices(catalog: catalog, favorites: favorites, query: "")
        XCTAssertEqual(choices.favorites, [
            ModelConfig(provider: "second", model: "custom", reasoning: "2400"),
            ModelConfig(provider: "first", model: "same", reasoning: "high")])
        XCTAssertEqual(choices.providers.map(\.models), [["extra"], ["same"]])
        let search = ModelChoices(catalog: catalog, favorites: favorites, query: " CUSTOM ")
        XCTAssertEqual(search.favorites, [favorites[0]])
        XCTAssertTrue(search.providers.isEmpty)
        XCTAssertTrue(favorites[1].sameModel(as: ModelConfig(provider: "first", model: "same")))
        XCTAssertFalse(favorites[1].sameModel(as: ModelConfig(provider: "second", model: "same")))
    }

    func testFavoriteEditsSendSingleHostPreferenceWithBudget() throws {
        let model = ModelConfig(provider: "first", model: "test", reasoning: "3200")
        for enabled in [true, false] {
            let patch = ModelPreferenceChange(favorite: enabled, model: model)
            let data = try JSONEncoder().encode(patch)
            let body = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            XCTAssertEqual(Set(body.keys), ["setting", "value"])
            XCTAssertEqual(body["setting"] as? String, enabled ? "favourite" : "unfavourite")
            let value = try XCTUnwrap(body["value"] as? [String: Any])
            XCTAssertEqual(value["provider"] as? String, "first")
            XCTAssertEqual(value["model"] as? String, "test")
            XCTAssertEqual(value["reasoning"] as? Int, 3200)
        }
    }

    func testWorkerOffDoesNotReplaceDefaultModel() throws {
        let patch = ModelPreferenceChange(role: .worker, value: nil)
        let data = try JSONEncoder().encode(patch)
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(body["setting"] as? String, "worker")
        XCTAssertTrue(body["value"] is NSNull)
    }

    func testReasoningChoicesFollowCatalogAndPreserveCustomBudget() {
        let details = WireModelDetails(efforts: ["low", "xhigh"])
        let choices = LibrarySupport.reasoningChoices(including: "1500", details: details)
        XCTAssertEqual(choices.map(\.value), [nil, "low", "max", "1500"])
    }

    @MainActor
    func testSwitchingThreadsKeepsDraftsSeparateAndReusesCurrentChat() throws {
        let key = String(repeating: "a", count: 64)
        let remote = Remote(try Pairing("celeste1 100.64.0.1:443 \(key) \(key)"))
        defer { remote.disconnect() }
        let session = SessionInfo(id: 3, workspace_id: workspace.id, main_thread_id: 9, title: "Project")
        let model = LibrarySessionModel(remote: remote, workspace: workspace, session: session)
        func target(_ id: UInt64) -> ThreadTarget {
            .attach(ThreadInfo(id: id, session_id: 3, title: "Thread \(id)", parent_thread_id: nil,
                               options: SessionOptions(provider: "host", model: "first"),
                               permission: "read_only", approval: "ask"))
        }
        model.select(target(9))
        let chat = try XCTUnwrap(model.chat)
        chat.draft = "Unsent work"
        model.showingThreads = true
        model.select(target(9))
        XCTAssertTrue(model.chat === chat)
        XCTAssertFalse(model.showingThreads)
        model.select(target(10))
        XCTAssertEqual(model.chat?.draft, "")
        XCTAssertEqual(model.chat?.threadID, 10)
        model.select(target(9))
        XCTAssertEqual(model.chat?.draft, "Unsent work")
        XCTAssertEqual(model.chat?.transcript.permission, "read_only")
    }
}
