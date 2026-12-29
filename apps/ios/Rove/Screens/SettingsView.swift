import SwiftUI

enum ThemeChoice: CaseIterable, Identifiable {
    case system, light, dark

    var id: Self { self }

    var title: LocalizedStringKey {
        switch self {
        case .system: "System"
        case .light: "Light"
        case .dark: "Dark"
        }
    }

    /// Nothing leaves the choice to the system.
    var colourScheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

struct SettingsView: View {
    @Binding var theme: ThemeChoice
    @Binding var accent: RoveAccent

    var body: some View {
        Form {
            Section {
                Picker("Theme", selection: $theme) {
                    ForEach(ThemeChoice.allCases) { Text($0.title).tag($0) }
                }
                Picker("Accent colour", selection: $accent) {
                    ForEach(RoveAccent.allCases, id: \.self) { choice in
                        Label {
                            Text(choice.title)
                        } icon: {
                            Image(systemName: "circle.fill").foregroundStyle(Color(choice.accent))
                        }
                        .tag(choice)
                    }
                }
                .pickerStyle(.navigationLink)
            } footer: {
                Text("These choices are not saved yet and last until you close Rove.")
            }
        }
    }
}

private extension RoveAccent {
    var title: LocalizedStringKey {
        switch self {
        case .ember: "Ember"
        case .amber: "Amber"
        case .moss: "Moss"
        case .tide: "Tide"
        case .iris: "Iris"
        case .rose: "Rose"
        case .ink: "Ink"
        }
    }
}
