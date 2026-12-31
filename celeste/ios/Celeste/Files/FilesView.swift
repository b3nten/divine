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
        .background(.background)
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
        VStack(spacing: 14) {
            ProgressView()
                .controlSize(.large)
            HStack(spacing: 6) {
                Image(systemName: "sparkles")
                Text("Opening folder…")
            }
            .font(.system(.subheadline, design: .rounded))
            .foregroundStyle(.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func errorState(_ message: String) -> some View {
        ScrollView {
            ContentUnavailableView {
                Label("Couldn't Load Folder", systemImage: "exclamationmark.triangle")
            } description: {
                Text(message)
            } actions: {
                Button {
                    Task { await model.load() }
                } label: {
                    Label("Try Again", systemImage: "arrow.clockwise")
                }
                .buttonStyle(.glassProminent)
            }
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private var emptyState: some View {
        ScrollView {
            ContentUnavailableView {
                Label(emptyTitle, systemImage: emptySymbol)
            } description: {
                Text(emptyDescription)
            } actions: {
                if isFiltering {
                    Button("Clear Filter") { model.query = "" }
                        .buttonStyle(.glass)
                } else {
                    Button {
                        showNewFile = true
                    } label: {
                        Label("New File", systemImage: "doc.badge.plus")
                    }
                    .buttonStyle(.glassProminent)
                }
            }
            .padding(.top, 56)
        }
        .refreshable { await model.load() }
    }

    private var entryList: some View {
        List {
            if let error = model.errorMessage {
                Section {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        Text("Couldn't refresh: \(error)")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                        Spacer(minLength: 8)
                        Button("Retry") { Task { await model.load() } }
                            .font(.footnote.weight(.semibold))
                            .buttonStyle(.plain)
                    }
                }
            }
            Section {
                ForEach(model.visibleEntries) { entry in
                    row(for: entry)
                }
            } footer: {
                if model.truncated {
                    Text("Showing the first \(model.entries.count) items in this folder.")
                } else if model.showHidden {
                    Text("Hidden files are shown.")
                }
            }
        }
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
                FileRow(entry: entry)
            }
        } else if entry.isFile {
            NavigationLink {
                FileScreen(
                    remote: model.remote,
                    workspace: model.workspace,
                    path: entry.path,
                    name: entry.name
                )
            } label: {
                FileRow(entry: entry)
            }
        } else {
            FileRow(entry: entry)
                .accessibilityHint(entry.kind == "link" ? "Links are not opened" : "Not a regular file")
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

    private var emptySymbol: String { isFiltering ? "magnifyingglass" : "sparkles" }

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

struct FileRow: View {
    let entry: FileEntry

    var body: some View {
        HStack(spacing: 12) {
            FileTypeIcon(name: entry.name, kind: entry.kind)
                .opacity(entry.isOpenable ? 1 : 0.45)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.name)
                    .font(.system(.body, design: .rounded))
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .foregroundStyle(entry.isOpenable ? Color.primary : Color.secondary)
                Text(entry.detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            if !entry.isOpenable {
                Image(systemName: entry.kind == "link" ? "link" : "lock")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.tertiary)
            }
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }
}

struct FileTypeIcon: View {
    let name: String
    let kind: String

    var body: some View {
        let style = FileFormat.style(name: name, kind: kind)
        Image(systemName: style.symbol)
            .font(.system(size: 17, weight: .semibold))
            .symbolRenderingMode(.hierarchical)
            .foregroundStyle(style.tint)
            .frame(width: 34, height: 34)
            .background(
                style.tint.opacity(0.14),
                in: RoundedRectangle(cornerRadius: 9, style: .continuous)
            )
            .accessibilityHidden(true)
    }
}

struct CreateErrorBanner: View {
    let message: String
    let dismiss: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
            Text(message)
                .font(.footnote)
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 8)
            Button("Dismiss", action: dismiss)
                .font(.footnote.weight(.semibold))
                .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.orange.opacity(0.12))
        .overlay(alignment: .bottom) { Divider().opacity(0.5) }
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
