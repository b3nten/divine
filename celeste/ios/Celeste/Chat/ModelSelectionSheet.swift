import SwiftUI

enum ModelRole: String, Identifiable {
    case model, worker
    var id: Self { self }
    var title: String { self == .model ? "Main Model" : "Worker Model" }
    var symbol: String { self == .model ? "cpu" : "person.2" }
}

/// Clearing the worker must send an explicit null in the tagged preference change.
struct ModelPreferenceChange: Encodable {
    private let setting: String
    private let value: ModelConfig?

    init(role: ModelRole, value: ModelConfig?) {
        self.setting = role.rawValue
        self.value = value
    }

    init(favorite: Bool, model: ModelConfig) {
        setting = favorite ? "favourite" : "unfavourite"
        value = model
    }

    enum CodingKeys: String, CodingKey { case setting, value }

    func encode(to encoder: Encoder) throws {
        var body = encoder.container(keyedBy: CodingKeys.self)
        try body.encode(setting, forKey: .setting)
        try body.encode(value, forKey: .value)
    }
}

/// Star changes are shared across both pickers and the TUI. They are saved
/// independently of the draft model selection, even if the sheet is canceled.
@MainActor
private final class ModelFavorites: ObservableObject {
    @Published var models: [ModelConfig] = []
    @Published private(set) var updating: ModelConfig?
    @Published var error: String?

    func set(_ favorite: Bool, for model: ModelConfig, on remote: Remote) async {
        guard updating == nil else { return }
        updating = model
        defer { updating = nil }
        do {
            let updated: Preferences = try await remote.request(
                "PATCH", LibraryAPI.preferences, ModelPreferenceChange(favorite: favorite, model: model))
            models = updated.favourites ?? []
        } catch {
            self.error = LibraryErrorText.describe(error)
        }
    }
}

/// The workspace edits host defaults. The composer only edits its attached thread.
struct ModelSelectionSheet: View {
    let remote: Remote
    let role: ModelRole
    var store: ChatStore? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @StateObject private var favorites = ModelFavorites()
    @State private var catalog: [WireProviderInfo] = []
    @State private var selected: ModelConfig?
    @State private var loaded = false
    @State private var saving = false
    @State private var error: String?

    private var title: String {
        store == nil ? "Default \(role.title)" : role.title
    }

    private var selectedDetails: WireModelDetails? {
        guard let selected else { return nil }
        return catalog.first { $0.id == selected.provider }?.details[selected.model]
    }

    var body: some View {
        NavigationStack {
            List {
                if let error {
                    Section {
                        HStack(alignment: .top, spacing: 9) {
                            PixelIcon(glyph: .warning, size: 14, color: AngelPalette.crimson(scheme))
                            VStack(alignment: .leading, spacing: 8) {
                                Text(error)
                                    .font(AngelFont.body(.footnote))
                                    .foregroundStyle(AngelPalette.pearl(scheme))
                                    .fixedSize(horizontal: false, vertical: true)
                                if !loaded {
                                    Button("Try Again") { Task { await load() } }
                                        .buttonStyle(LibraryPixelButtonStyle(prominent: false, compact: true))
                                }
                            }
                            Spacer(minLength: 0)
                        }
                        .pixelListRow(border: AngelPalette.crimson(scheme).opacity(0.55))
                    }
                }
                if loaded {
                    selection
                    if role == .worker, let store {
                        WorkerActivity(store: store)
                    }
                } else if error == nil {
                    HStack(spacing: 10) {
                        PixelSpinner(size: 14)
                        Text("LOADING MODELS…")
                            .font(AngelFont.tag(10))
                            .tracking(1.0)
                            .foregroundStyle(AngelPalette.lavender(scheme))
                    }
                    .frame(maxWidth: .infinity)
                    .pixelListRow(verticalPadding: 16)
                }
            }
            .pixelListCanvas()
            .navigationTitle(title)
            .toolbarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel) { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { Task { await save() } }
                        .disabled(!loaded || saving || (role == .model && selected == nil))
                }
            }
            .disabled(saving)
            .task { if !loaded { await load() } }
        }
        .alert("Couldn’t Update Favorites", isPresented: Binding(
            get: { favorites.error != nil }, set: { if !$0 { favorites.error = nil } }
        )) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(favorites.error ?? "")
        }
        .interactiveDismissDisabled(saving)
        .presentationDetents([.medium, .large])
        .presentationBackground(AngelPalette.canvas(scheme))
    }

    private var selection: some View {
        Section {
            NavigationLink {
                ModelCatalog(remote: remote, catalog: catalog, role: role,
                             favorites: favorites, selection: $selected)
            } label: {
                HStack(spacing: 10) {
                    PixelIcon(glyph: .sliders, size: 13, color: AngelPalette.lavender(scheme))
                    VStack(alignment: .leading, spacing: 3) {
                        Text("MODEL")
                            .font(AngelFont.tag(9.5))
                            .tracking(0.8)
                            .foregroundStyle(AngelPalette.muted(scheme))
                        if let selected {
                            Text(selected.model)
                                .font(AngelFont.mono(.callout, weight: .semibold))
                                .foregroundStyle(AngelPalette.pearl(scheme))
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Text(LibraryProvider.displayName(selected.provider))
                                .font(AngelFont.mono(.caption2))
                                .foregroundStyle(AngelPalette.muted(scheme))
                            HStack(spacing: 5) {
                                PixelTag(
                                    text: LibrarySupport.reasoningTitle(selected.reasoning),
                                    glyph: .bolt,
                                    tint: AngelPalette.cerulean(scheme)
                                )
                                if let context = ChatFormat.tokenCount(selectedDetails?.context) {
                                    PixelTag(
                                        text: context,
                                        glyph: .compress,
                                        tint: AngelPalette.mint(scheme)
                                    )
                                }
                            }
                        } else {
                            Text(role == .worker ? "None" : "Unavailable")
                                .font(AngelFont.body(.callout))
                                .foregroundStyle(AngelPalette.muted(scheme))
                        }
                    }
                    Spacer(minLength: 8)
                    PixelIcon(glyph: .chevronRight, size: 9, color: AngelPalette.muted(scheme))
                }
            }
            .navigationLinkIndicatorVisibility(.hidden)
            .pixelListRow()
            .disabled(catalog.isEmpty && favorites.models.isEmpty && role == .model)
            if let selected {
                reasoningRow(selected: selected, details: selectedDetails)
                favoriteAction(selected)
            }
            if firstModel == nil && favorites.models.isEmpty {
                HStack(alignment: .top, spacing: 8) {
                    PixelIcon(glyph: .warning, size: 12, color: AngelPalette.gold(scheme))
                    Text("No models available. Add a provider on the host.")
                        .font(AngelFont.body(.footnote))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .pixelListRow()
            }
        } footer: {
            if store == nil {
                PixelListFooter(text: "Applies to new threads across all workspaces, including those started in the terminal.")
            } else if role == .worker {
                PixelListFooter(text: "Choose None to disable delegation for this thread.")
            } else {
                PixelListFooter(text: "Changes the main model for this thread only.")
            }
        }
    }

    @ViewBuilder
    private func reasoningRow(selected: ModelConfig, details: WireModelDetails?) -> some View {
        let choices = LibrarySupport.reasoningChoices(including: selected.reasoning, details: details)
        HStack(spacing: 10) {
            PixelIcon(glyph: .bolt, size: 12, color: AngelPalette.gold(scheme))
            Text("REASONING")
                .font(AngelFont.tag(9.5))
                .tracking(0.8)
                .foregroundStyle(AngelPalette.muted(scheme))
            Spacer(minLength: 8)
            Menu {
                Picker("Reasoning", selection: Binding(
                    get: { self.selected?.reasoning },
                    set: { self.selected?.reasoning = $0 }
                )) {
                    ForEach(choices) { choice in
                        Text(choice.title).tag(choice.value)
                    }
                }
            } label: {
                HStack(spacing: 6) {
                    PixelTag(
                        text: LibrarySupport.reasoningTitle(selected.reasoning),
                        tint: AngelPalette.cerulean(scheme)
                    )
                    PixelIcon(glyph: .chevronDown, size: 9, color: AngelPalette.muted(scheme))
                }
            }
            .buttonStyle(.plain)
        }
        .pixelListRow()
    }

    private func favoriteAction(_ model: ModelConfig) -> some View {
        let saved = favorites.models.first { $0.sameModel(as: model) }
        let remove = saved == model
        let title = remove ? "Remove from Favorites" : saved == nil ? "Add to Favorites" : "Update Favorite Reasoning"
        return Button {
            Task { await favorites.set(!remove, for: model, on: remote) }
        } label: {
            HStack(spacing: 9) {
                if model.sameModel(as: favorites.updating) {
                    PixelSpinner(size: 12, color: AngelPalette.gold(scheme))
                } else {
                    PixelIcon(glyph: .star4, size: 12, color: AngelPalette.gold(scheme))
                }
                Text(title.uppercased())
                    .font(AngelFont.tag(10))
                    .tracking(0.7)
                    .foregroundStyle(AngelPalette.gold(scheme))
                Spacer(minLength: 0)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .pixelListRow()
        .disabled(favorites.updating != nil)
    }

    private var firstModel: ModelConfig? {
        guard let provider = catalog.first, let name = provider.models.first else { return nil }
        return ModelConfig(provider: provider.id, model: name)
    }

    private func load() async {
        error = nil
        do {
            let saved: ModelConfig?
            async let preferences: Preferences = remote.get(LibraryAPI.preferences)
            if let store {
                await store.loadProvidersIfNeeded()
                guard let providers = store.providers else {
                    throw RemoteError.failure(store.providersError ?? "Couldn’t load the model catalog.")
                }
                catalog = providers.filter { !$0.models.isEmpty }
                let options = store.transcript.options.core()
                saved = role == .worker ? options.worker :
                    ModelConfig(provider: options.provider, model: options.model, reasoning: options.reasoning)
            } else {
                async let providers: [WireProviderInfo] = remote.get(LibraryAPI.providers)
                let prefs = try await preferences
                catalog = try await providers.filter { !$0.models.isEmpty }
                saved = role == .worker ? prefs.worker : prefs.model
            }
            favorites.models = try await preferences.favourites ?? []
            selected = saved ?? (role == .model ? firstModel : nil)
            loaded = true
        } catch {
            self.error = LibraryErrorText.describe(error)
        }
    }

    private func save() async {
        guard !saving else { return }
        saving = true
        defer { saving = false }
        do {
            if let store {
                if role == .worker {
                    try await store.changeWorker(selected)
                } else if let selected {
                    try await store.changeModel(selected)
                }
            } else {
                let _: Preferences = try await remote.request(
                    "PATCH", LibraryAPI.preferences, ModelPreferenceChange(role: role, value: selected))
            }
            dismiss()
        } catch {
            self.error = LibraryErrorText.describe(error)
        }
    }
}

/// Keep saved models in host order, including manual IDs absent from the
/// provider catalog. Only remove duplicates from the same provider.
struct ModelChoices {
    let favorites: [ModelConfig]
    let providers: [WireProviderInfo]

    init(catalog: [WireProviderInfo], favorites: [ModelConfig], query: String) {
        let query = LibrarySupport.trimmed(query)
        func matches(_ name: String) -> Bool {
            query.isEmpty || name.localizedCaseInsensitiveContains(query)
        }
        self.favorites = favorites.filter { matches($0.provider) || matches($0.model) }
        let byProvider = Dictionary(grouping: favorites, by: \.provider)
        providers = catalog.compactMap { provider in
            let names = Set(byProvider[provider.id, default: []].map(\.model))
            let includeAll = matches(provider.id)
            let models = provider.models.filter { !names.contains($0) && (includeAll || matches($0)) }
            return models.isEmpty ? nil : WireProviderInfo(id: provider.id, models: models)
        }
    }
}

private struct ModelCatalog: View {
    let remote: Remote
    let catalog: [WireProviderInfo]
    let role: ModelRole
    @ObservedObject var favorites: ModelFavorites
    @Binding var selection: ModelConfig?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var query = ""

    var body: some View {
        let matches = ModelChoices(catalog: catalog, favorites: favorites.models, query: query)
        let showNone = role == .worker && (query.isEmpty || "None".localizedCaseInsensitiveContains(query))
        List {
            if showNone {
                choice("None", selected: selection == nil) { selection = nil }
                    .pixelListRow()
            }
            if !matches.favorites.isEmpty {
                Section {
                    ForEach(matches.favorites, id: \.self) { config in
                        modelRow(config, favorite: true)
                    }
                } header: {
                    PixelListSectionHeader(
                        title: "Favorites",
                        glyph: .star4,
                        count: matches.favorites.count,
                        tint: AngelPalette.gold(scheme)
                    )
                }
            }
            ForEach(matches.providers) { provider in
                Section {
                    ForEach(provider.models, id: \.self) { name in
                        modelRow(ModelConfig(provider: provider.id, model: name), favorite: false)
                    }
                } header: {
                    PixelListSectionHeader(
                        title: LibraryProvider.displayName(provider.id),
                        glyph: .sliders,
                        count: provider.models.count
                    )
                }
            }
        }
        .pixelListCanvas()
        .overlay {
            if matches.providers.isEmpty && matches.favorites.isEmpty && !showNone {
                VStack(spacing: 10) {
                    PixelIcon(glyph: .search, size: 24, color: AngelPalette.muted(scheme))
                    Text("NO MODELS MATCH")
                        .font(AngelFont.tag(10.5))
                        .tracking(1.0)
                        .foregroundStyle(AngelPalette.lavender(scheme))
                    Text("Nothing matches “\(query)”.")
                        .font(AngelFont.body(.footnote))
                        .foregroundStyle(AngelPalette.muted(scheme))
                        .multilineTextAlignment(.center)
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 16)
                .pixelPanel(
                    fill: AngelPalette.surface(scheme),
                    border: AngelPalette.border(scheme),
                    corner: 4,
                    shadowOffset: 2
                )
            }
        }
        .navigationTitle("Choose Model")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $query, prompt: "Model or provider")
    }

    private func modelRow(_ config: ModelConfig, favorite: Bool) -> some View {
        let current = config.sameModel(as: selection)
        let detail = favorite
            ? "\(LibraryProvider.displayName(config.provider)) · \(LibrarySupport.reasoningTitle(config.reasoning))"
            : nil
        return HStack(spacing: 8) {
            choice(config.model, detail: detail, selected: current) {
                if favorite || !current { selection = config }
            }
            Button {
                let value = current ? selection ?? config : config
                Task { await favorites.set(!favorite, for: value, on: remote) }
            } label: {
                Group {
                    if config.sameModel(as: favorites.updating) {
                        PixelSpinner(size: 12, color: AngelPalette.gold(scheme))
                    } else {
                        PixelIcon(
                            glyph: .star4,
                            size: 12,
                            color: favorite ? AngelPalette.gold(scheme) : AngelPalette.muted(scheme)
                        )
                    }
                }
                .frame(width: 40, height: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(favorites.updating != nil)
            .accessibilityLabel(favorite ? "Remove \(config.model) from favorites" : "Add \(config.model) to favorites")
        }
        .pixelListRow()
    }

    private func choice(_ name: String, detail: String? = nil, selected: Bool,
                        select: @escaping () -> Void) -> some View {
        Button {
            select()
            dismiss()
        } label: {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(name)
                        .font(AngelFont.mono(.callout, weight: selected ? .semibold : .regular))
                        .foregroundStyle(AngelPalette.pearl(scheme))
                        .lineLimit(1)
                        .truncationMode(.middle)
                    if let detail {
                        Text(detail)
                            .font(AngelFont.mono(.caption2))
                            .foregroundStyle(AngelPalette.muted(scheme))
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 8)
                if selected {
                    PixelIcon(glyph: .check, size: 11, color: AngelPalette.mint(scheme))
                }
            }
            .frame(minHeight: 30)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct WorkerActivity: View {
    @ObservedObject var store: ChatStore
    @Environment(\.colorScheme) private var scheme
    @State private var error: String?

    var body: some View {
        if let activity = store.transcript.subagents {
            Section {
                ForEach(activity.instances) { instance in
                    HStack(alignment: .top, spacing: 10) {
                        PixelIcon(glyph: .workers, size: 12, color: AngelPalette.cerulean(scheme))
                        VStack(alignment: .leading, spacing: 3) {
                            Text(instance.id)
                                .font(AngelFont.mono(.subheadline, weight: .semibold))
                                .foregroundStyle(AngelPalette.pearl(scheme))
                            Text(instance.task)
                                .font(AngelFont.body(.footnote))
                                .foregroundStyle(AngelPalette.pearl(scheme))
                                .lineLimit(3)
                            PixelTag(
                                text: instance.running ? "Running" : "Idle",
                                glyph: instance.running ? .bolt : .check,
                                tint: instance.running ? AngelPalette.gold(scheme) : AngelPalette.muted(scheme)
                            )
                        }
                        Spacer(minLength: 8)
                        Button("Stop", role: .destructive) {
                            Task {
                                do { try await store.stopWorker(instance.id) }
                                catch { self.error = LibraryErrorText.describe(error) }
                            }
                        }
                        .buttonStyle(LibraryPixelButtonStyle(
                            prominent: false,
                            tint: AngelPalette.crimson(scheme),
                            compact: true
                        ))
                    }
                    .pixelListRow()
                }
                if let error {
                    HStack(alignment: .top, spacing: 8) {
                        PixelIcon(glyph: .warning, size: 12, color: AngelPalette.crimson(scheme))
                        Text(error)
                            .font(AngelFont.body(.footnote))
                            .foregroundStyle(AngelPalette.crimson(scheme))
                            .fixedSize(horizontal: false, vertical: true)
                        Spacer(minLength: 0)
                    }
                    .pixelListRow(border: AngelPalette.crimson(scheme).opacity(0.55))
                }
            } header: {
                PixelListSectionHeader(
                    title: "Workers",
                    glyph: .workers,
                    count: activity.instances.count
                )
            }
        }
    }
}
