import SwiftUI

/// Registers an absolute folder path on the host as a workspace. Pushed from
/// the library; replaces itself with the workspace dashboard on success.
struct LibraryRegisterView: View {
    @EnvironmentObject private var router: LibraryRouter
    @Environment(\.colorScheme) private var scheme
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
        .background(AngelPalette.canvas(scheme).ignoresSafeArea())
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
                    .font(AngelFont.display(.title3, weight: .bold))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                Text("Use an absolute path that already exists on your host.")
                    .font(AngelFont.body(.subheadline))
                    .foregroundStyle(AngelPalette.muted(scheme))
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.top, 6)
    }

    private var pathCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 6) {
                PixelIcon(glyph: .star4, size: 9, color: AngelPalette.gold(scheme))
                Text("FOLDER PATH ON HOST")
                    .font(AngelFont.tag(10))
                    .tracking(1.1)
                    .foregroundStyle(AngelPalette.lavender(scheme))
            }
            HStack(spacing: 9) {
                PixelIcon(glyph: .folder, size: 14, color: AngelPalette.lavender(scheme))
                TextField("/Users/you/projects/celeste", text: $model.path)
                    .font(.libraryMono(.callout))
                    .foregroundStyle(AngelPalette.pearl(scheme))
                    .focused($pathFocused)
                    .onSubmit { Task { await submit() } }
                    .libraryPathEntry()
                    .disabled(model.isSubmitting)
                    .accessibilityLabel(Text("Folder path on host"))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .background(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .fill(AngelPalette.recessed(scheme))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 4, style: .circular)
                    .strokeBorder(fieldBorder, lineWidth: pathFocused ? 1.5 : 1)
            )
            if let validation = model.validationMessage {
                HStack(alignment: .top, spacing: 6) {
                    PixelIcon(glyph: .warning, size: 11, color: AngelPalette.gold(scheme))
                    Text(validation)
                        .font(AngelFont.mono(.caption))
                        .foregroundStyle(AngelPalette.gold(scheme))
                        .fixedSize(horizontal: false, vertical: true)
                }
            } else {
                Text("The folder name becomes the workspace name.")
                    .font(AngelFont.mono(.caption2))
                    .foregroundStyle(AngelPalette.muted(scheme))
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .pixelPanel(
            fill: AngelPalette.surface(scheme).opacity(0.94),
            border: pathFocused
                ? AngelPalette.lavender(scheme).opacity(0.75)
                : AngelPalette.lavender(scheme).opacity(scheme == .dark ? 0.42 : 0.5),
            corner: 6,
            shadowOffset: 4
        )
    }

    private var submitButton: some View {
        Button {
            Task { await submit() }
        } label: {
            HStack(spacing: 8) {
                if model.isSubmitting {
                    PixelSpinner(size: 14, color: scheme == .dark ? AngelPalette.canvas(scheme) : .white)
                } else {
                    PixelIcon(glyph: .folder, size: 12)
                }
                Text(model.isSubmitting ? "REGISTERING…" : "REGISTER WORKSPACE")
                    .tracking(0.8)
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(LibraryPixelButtonStyle(prominent: true))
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
        HStack(alignment: .top, spacing: 9) {
            LibrarySymbolIcon(symbol: symbol, size: 12, color: AngelPalette.lavender(scheme))
                .frame(width: 18, height: 16)
            Text(text)
                .font(AngelFont.body(.caption))
                .foregroundStyle(AngelPalette.muted(scheme))
                .fixedSize(horizontal: false, vertical: true)
                .multilineTextAlignmentLeading()
        }
    }

    // MARK: Actions

    private var fieldBorder: Color {
        if model.validationMessage != nil { return AngelPalette.gold(scheme).opacity(0.75) }
        return pathFocused ? AngelPalette.lavender(scheme).opacity(0.8) : AngelPalette.border(scheme)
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
