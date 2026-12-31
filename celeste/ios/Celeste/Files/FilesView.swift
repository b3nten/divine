import SwiftUI

/// Root of the file browser for one workspace. Pushed into the app's existing
/// NavigationStack; folders and files push further screens onto that stack.
struct FilesView: View {
    let remote: Remote
    let workspace: Workspace

    init(remote: Remote, workspace: Workspace) {
        self.remote = remote
        self.workspace = workspace
    }

    var body: some View {
        DirectoryScreen(remote: remote, workspace: workspace, path: "")
    }
}

/// One directory: a filterable, refreshable list of folders and files. Each
/// screen owns its model so pushing and popping folders keeps their state.
struct DirectoryScreen: View {
    @StateObject private var model: DirectoryModel
    @Environment(\.colorScheme) private var scheme

    @State private var showNewFile = false
    @State private var newFileName = ""
    @State private var createError: String?

    init(remote: Remote, workspace: Workspace, path: String) {
        _model = StateObject(
            wrappedValue: DirectoryModel(remote: remote, workspace: workspace, path: path)
        )
    }

    var body: some View {
        VStack(spacing: 0) {
            if let createError {
                CreateErrorBanner(message: createError) { self.createError = nil }
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
            content
        }
        .animation(.snappy(duration: 0.25), value: createError)
        .background(AngelPalette.canvas(scheme))
        .navigationTitle(model.title)
        .navigationSubtitle(model.subtitle)
        .toolbarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .searchable(text: $model.query, prompt: "Filter this folder")
        .task { await model.loadIfNeeded() }
        .alert("New File", isPresented: $showNewFile) {
            TextField("File name", text: $newFileName)
                .filesFileNameEntry()
            Button("Cancel", role: .cancel) { newFileName = "" }
            Button("Create") {
                let name = newFileName
                newFileName = ""
                Task { await createFile(named: name) }
            }
        } message: {
            Text(
                model.path.isEmpty
                    ? "Creates an empty file in this folder."
                    : "Creates an empty file in \(model.path)."
            )
        }
    }

    @ViewBuilder private var content: some View {
        if model.entries.isEmpty && model.isLoading {
            loadingState
        } else if model.entries.isEmpty, let error = model.errorMessage {
            errorState(error)
        } else if model.visibleEntries.isEmpty {
            emptyState
        } else {
            entryList
        }
    }

    private var loadingState: some View {
        VStack(spacing: 12) {
            PixelSpinner(size: 18)
            HStack(spacing: 6) {
                PixelIcon(glyph: .sparkle, size: 11, color: AngelPalette.lavender(scheme))
                Text("Opening folder…")
                    .font(AngelFont.mono(size: 12, weight: .medium))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            VStack(spacing: 12) {
                PixelIcon(glyph: .warning, size: 32, color: AngelPalette.crimson(scheme))
                Text("Couldn't Load Folder")
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text(message)
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                Button {
                    Task { await model.load() }
                } label: {
                    HStack(spacing: 6) {
                        PixelIcon(glyph: .refresh, size: 11)
                        Text("Try Again")
                            .font(AngelFont.mono(size: 13, weight: .semibold))
                    }
                }
                .buttonStyle(.glassProminent)
                .padding(.top, 4)
            }
            .padding(20)
            .frame(maxWidth: .infinity)
            .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
            .padding(.horizontal, 18)
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private var emptyState: some View {
        ScrollView {
            VStack(spacing: 12) {
                PixelIcon(
                    glyph: isFiltering ? .search : .folder,
                    size: 32,
                    color: AngelPalette.lavender(scheme)
                )
                Text(emptyTitle)
                    .font(AngelFont.display(.headline))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text(emptyDescription)
                    .font(AngelFont.mono(size: 12))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                if isFiltering {
                    Button("Clear Filter") { model.query = "" }
                        .buttonStyle(.glass)
                        .padding(.top, 4)
                } else {
                    Button {
                        showNewFile = true
                    } label: {
                        HStack(spacing: 6) {
                            PixelIcon(glyph: .plus, size: 11)
                            Text("New File")
                                .font(AngelFont.mono(size: 13, weight: .semibold))
                        }
                    }
                    .buttonStyle(.glassProminent)
                    .padding(.top, 4)
                }
            }
            .padding(20)
            .frame(maxWidth: .infinity)
            .pixelPanel(fill: AngelPalette.surface(scheme), border: AngelPalette.border(scheme))
            .padding(.horizontal, 18)
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private var entryList: some View {
        List {
            if let error = model.errorMessage {
                FilesRefreshErrorRow(message: error) {
                    Task { await model.load() }
                }
                .pixelPlainRow()
            }
            Section {
                ForEach(model.visibleEntries) { entry in
                    row(for: entry)
                }
            } header: {
                PixelListSectionHeader(
                    title: isFiltering ? "Matches" : "Contents",
                    glyph: isFiltering ? .search : .folder,
                    count: model.visibleEntries.count,
                    tint: AngelPalette.lavender(scheme)
                )
            } footer: {
                if model.truncated {
                    PixelListFooter(text: "Showing the first \(model.entries.count) items in this folder.")
                } else if model.showHidden {
                    PixelListFooter(text: "Hidden files are shown.")
                }
            }
        }
        .pixelListCanvas()
        .refreshable { await model.load() }
    }

    @ViewBuilder private func row(for entry: FileEntry) -> some View {
        if entry.isDirectory {
            NavigationLink {
                DirectoryScreen(
                    remote: model.remote,
                    workspace: model.workspace,
                    path: entry.path
                )
            } label: {
                FileRow(entry: entry, showsDisclosure: true)
            }
            .navigationLinkIndicatorVisibility(.hidden)
            .pixelListRow()
        } else if entry.isFile {
            NavigationLink {
                FileScreen(
                    remote: model.remote,
                    workspace: model.workspace,
                    path: entry.path,
                    name: entry.name
                )
            } label: {
                FileRow(entry: entry, showsDisclosure: true)
            }
            .navigationLinkIndicatorVisibility(.hidden)
            .pixelListRow()
        } else {
            FileRow(entry: entry)
                .accessibilityHint(entry.kind == "link" ? "Links are not opened" : "Not a regular file")
                .pixelListRow()
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            Button {
                Task { await model.load() }
            } label: {
                Label("Refresh", systemImage: "arrow.clockwise")
            }
            .disabled(model.isLoading)

            Menu {
                Button {
                    Task { await model.setHidden(!model.showHidden) }
                } label: {
                    Label(
                        model.showHidden ? "Hide Hidden Files" : "Show Hidden Files",
                        systemImage: model.showHidden ? "eye.slash" : "eye"
                    )
                }
                Button {
                    showNewFile = true
                } label: {
                    Label("New File…", systemImage: "doc.badge.plus")
                }
            } label: {
                Label("More", systemImage: "ellipsis.circle")
            }
        }
    }

    private var isFiltering: Bool {
        !model.query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var emptyTitle: String { isFiltering ? "No Matches" : "Empty Folder" }

    private var emptyDescription: String {
        if isFiltering {
            return "Nothing in this folder matches “\(model.query)”."
        }
        return model.showHidden
            ? "There's nothing in this folder yet."
            : "There's nothing here yet. Create a file, or show hidden files from the menu."
    }

    private func createFile(named name: String) async {
        if let message = await model.createFile(named: name) {
            createError = message
        } else {
            createError = nil
        }
    }
}

/// Pixel-beveled inline refresh failure with a retry action.
private struct FilesRefreshErrorRow: View {
    let message: String
    let retry: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            PixelIcon(glyph: .warning, size: 12, color: AngelPalette.gold(scheme))
            Text("Couldn't refresh: \(message)")
                .font(AngelFont.mono(size: 11.5))
                .foregroundStyle(AngelPalette.muted(scheme))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Retry", action: retry)
                .font(AngelFont.tag(10))
                .buttonStyle(.plain)
                .foregroundStyle(AngelPalette.lavender(scheme))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.gold(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
    }
}

struct FileRow: View {
    let entry: FileEntry
    var showsDisclosure: Bool = false
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 12) {
            FileTypeIcon(name: entry.name, kind: entry.kind)
                .opacity(entry.isOpenable ? 1 : 0.45)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                    .font(AngelFont.mono(size: 14, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(
                        entry.isOpenable ? AngelPalette.pearl(scheme) : AngelPalette.muted(scheme)
                    )
                Text(detailText)
                    .font(AngelFont.mono(size: 11))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            if let sizeTag {
                PixelTag(text: sizeTag, tint: AngelPalette.cerulean(scheme))
            }
            if !entry.isOpenable {
                PixelIcon(
                    glyph: entry.kind == "link" ? .paperclip : .lock,
                    size: 10,
                    color: AngelPalette.muted(scheme)
                )
            } else if showsDisclosure {
                PixelIcon(glyph: .chevronRight, size: 9, color: AngelPalette.muted(scheme))
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var detailText: String {
        if entry.isFile {
            return entry.modifiedDate.formatted(.relative(presentation: .named))
        }
        return entry.detail
    }

    private var sizeTag: String? {
        guard entry.isFile else { return nil }
        return Int64(clamping: entry.size).formatted(.byteCount(style: .file))
    }
}

struct FileTypeIcon: View {
    let name: String
    let kind: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        let style = FileFormat.style(name: name, kind: kind)
        let tint = Self.pixelTint(for: style, scheme: scheme)
        let glyph: PixelGlyph = kind == "dir" ? .folder : Self.pixelGlyph(for: style)
        PixelIcon(glyph: glyph, size: 16, color: tint)
            .frame(width: 34, height: 34)
            .background(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(tint.opacity(scheme == .dark ? 0.16 : 0.11))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(tint.opacity(0.42), lineWidth: 1)
            )
            .accessibilityHidden(true)
    }

    private static func pixelGlyph(for style: FileKindStyle) -> PixelGlyph {
        switch style {
        case .folder: .folder
        case .code: .terminal
        case .sheet: .sliders
        default: .file
        }
    }

    private static func pixelTint(for style: FileKindStyle, scheme: ColorScheme) -> Color {
        switch style {
        case .folder: AngelPalette.lavender(scheme)
        case .image: AngelPalette.cerulean(scheme)
        case .pdf: AngelPalette.crimson(scheme)
        case .code: AngelPalette.rose(scheme)
        case .text: AngelPalette.cerulean(scheme)
        case .archive: AngelPalette.gold(scheme)
        case .media: AngelPalette.rose(scheme)
        case .sheet: AngelPalette.mint(scheme)
        case .other: AngelPalette.muted(scheme)
        }
    }
}

struct CreateErrorBanner: View {
    let message: String
    let dismiss: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            PixelIcon(glyph: .warning, size: 12, color: AngelPalette.crimson(scheme))
            Text(message)
                .font(AngelFont.mono(size: 11.5))
                .foregroundStyle(AngelPalette.pearl(scheme))
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Dismiss", action: dismiss)
                .font(AngelFont.tag(10))
                .buttonStyle(.plain)
                .foregroundStyle(AngelPalette.crimson(scheme))
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .pixelPanel(
            fill: AngelPalette.surface(scheme),
            border: AngelPalette.crimson(scheme).opacity(0.55),
            corner: 4,
            shadowOffset: 2
        )
        .padding(.horizontal, 14)
        .padding(.top, 6)
        .padding(.bottom, 2)
    }
}

private extension View {
    /// File names must not be auto-capitalised or auto-corrected on iOS.
    @ViewBuilder func filesFileNameEntry() -> some View {
        #if os(iOS)
        self
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        #else
        self.autocorrectionDisabled()
        #endif
    }
}
