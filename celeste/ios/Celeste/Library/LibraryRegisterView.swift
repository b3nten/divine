import SwiftUI

/// Registers an absolute folder path on the host as a workspace. Pushed from
/// the library; replaces itself with the workspace dashboard on success.
struct LibraryRegisterView: View {
    @EnvironmentObject private var router: LibraryRouter
    @ObservedObject var library: LibraryModel
    @StateObject private var model: LibraryRegisterModel

    @FocusState private var pathFocused: Bool
    @State private var didAutoFocus = false

    init(remote: Remote, library: LibraryModel) {
        self.library = library
        _model = StateObject(wrappedValue: LibraryRegisterModel(remote: remote))
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                hero
                pathCard
                if let error = model.errorMessage {
                    LibraryErrorRow(message: error, dismiss: { model.clearError() })
                }
                submitButton
                tips
            }
            .padding(.horizontal, 20)
            .padding(.top, 10)
            .padding(.bottom, 36)
            .frame(maxWidth: 620, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(.background)
        .navigationTitle("Register Workspace")
        .toolbarTitleDisplayMode(.inline)
        .task { await focusSoon() }
        .onChange(of: model.path) { _, _ in
            model.clearError()
        }
    }

    // MARK: Sections

    private var hero: some View {
        HStack(alignment: .center, spacing: 14) {
            LibraryEmblem(symbol: "folder.badge.plus", size: 52, sparkle: true)
            VStack(alignment: .leading, spacing: 4) {
                Text("Point Celeste at a folder")
                    .font(.system(.title3, design: .rounded, weight: .bold))
                Text("Use an absolute path that already exists on your host.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.top, 6)
    }

    private var pathCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Folder path on host")
                .font(.library(.footnote, .semibold))
                .foregroundStyle(.secondary)
            HStack(spacing: 9) {
                Image(systemName: "folder")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(LibraryTheme.iris)
                    .accessibilityHidden(true)
                TextField("/Users/you/projects/celeste", text: $model.path)
                    .font(.libraryMono(.callout))
                    .focused($pathFocused)
                    .onSubmit { Task { await submit() } }
                    .libraryPathEntry()
                    .disabled(model.isSubmitting)
                    .accessibilityLabel(Text("Folder path on host"))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .background(
                Color.primary.opacity(0.05),
                in: RoundedRectangle(cornerRadius: 12, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(fieldBorder, lineWidth: pathFocused ? 1.5 : 1)
            )
            if let validation = model.validationMessage {
                Label(validation, systemImage: "exclamationmark.circle.fill")
                    .font(.caption)
                    .foregroundStyle(.orange)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                Text("The folder name becomes the workspace name.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            .regularMaterial,
            in: RoundedRectangle(cornerRadius: 22, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.07), lineWidth: 1)
        )
    }

    private var submitButton: some View {
        Button {
            Task { await submit() }
        } label: {
            HStack(spacing: 8) {
                if model.isSubmitting {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Image(systemName: "folder.badge.plus")
                }
                Text(model.isSubmitting ? "Registering…" : "Register Workspace")
            }
            .font(.system(.body, design: .rounded, weight: .semibold))
            .frame(maxWidth: .infinity)
            .padding(.vertical, 3)
        }
        .buttonStyle(.glassProminent)
        .controlSize(.large)
        .disabled(!model.canSubmit)
    }

    private var tips: some View {
        VStack(alignment: .leading, spacing: 10) {
            tip(
                symbol: "internaldrive.fill",
                text: "The folder must already exist on your host. Celeste resolves its canonical path."
            )
            tip(
                symbol: "sparkles",
                text: "Registering a folder that's already in your library just opens it."
            )
            tip(
                symbol: "exclamationmark.triangle",
                text: "Relative paths and ~ aren't expanded — start with /."
            )
        }
        .padding(.top, 2)
    }

    private func tip(symbol: String, text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: symbol)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(LibraryTheme.iris)
                .frame(width: 18)
                .accessibilityHidden(true)
            Text(text)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
        }
    }

    // MARK: Actions

    private var fieldBorder: Color {
        if model.validationMessage != nil { return Color.orange.opacity(0.7) }
        return pathFocused ? LibraryTheme.iris.opacity(0.75) : Color.primary.opacity(0.08)
    }

    private func focusSoon() async {
        guard !didAutoFocus else { return }
        didAutoFocus = true
        try? await Task.sleep(for: .milliseconds(380))
        guard !Task.isCancelled else { return }
        pathFocused = true
    }

    private func submit() async {
        pathFocused = false
        guard let workspace = await model.submit() else { return }
        // Refresh the library list in the background so popping back is instant.
        Task { await library.refresh() }
        router.replaceTop(with: .workspace(workspace))
    }
}

private extension View {
    /// Folder paths must not be auto-capitalised or auto-corrected on iOS.
    @ViewBuilder func libraryPathEntry() -> some View {
        #if os(iOS)
        self
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        #else
        self.autocorrectionDisabled()
        #endif
    }
}
