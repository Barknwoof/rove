import SwiftUI

/// The sections and the one that is open. On an iPhone they are two levels, on an iPad they stand side by side.
struct RootView: View {
    @State private var section: RoveSection? = .home
    @State private var theme = ThemeChoice.system
    @State private var accent = RoveAccent.standard

    var body: some View {
        NavigationSplitView {
            List(selection: $section) {
                ForEach(RoveSection.groups) { group in
                    Section {
                        ForEach(group.sections) { section in
                            Label(section.title, systemImage: section.icon)
                        }
                    } header: {
                        if let title = group.title { Text(title) }
                    }
                }
            }
            .navigationTitle(Text(verbatim: "Rove"))
        } detail: {
            NavigationStack {
                detail(section ?? .home)
                    .navigationTitle((section ?? .home).title)
                    .navigationBarTitleDisplayMode(.inline)
            }
        }
        .tint(Color(accent.accent))
        .preferredColorScheme(theme.colourScheme)
    }

    @ViewBuilder
    private func detail(_ section: RoveSection) -> some View {
        switch section {
        case .settings: SettingsView(theme: $theme, accent: $accent)
        case .about: AboutView()
        default: LibraryView(section: section)
        }
    }
}
