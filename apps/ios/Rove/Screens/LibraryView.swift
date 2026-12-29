import SwiftUI

/// Every section that shows music, while the library is empty or cannot be opened: a blank sleeve, and what to know.
struct LibraryView: View {
    @Environment(CoreHost.self) private var core
    let section: RoveSection

    var body: some View {
        Page {
            Image(systemName: section.icon)
                .font(.system(size: RoveIcon.hero))
                .foregroundStyle(Color(RoveColours.outlineStrong))
                .frame(width: RoveSize.artworkHero, height: RoveSize.artworkHero)
                .background(Color(RoveColours.surfaceRaised), in: .rect(cornerRadius: RoveRadius.artwork))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: RoveSpacing.sm) {
                if case .failed(let problem) = core.state {
                    Text("Your library could not be opened").roveText(RoveType.title)
                    BodyText(advice(problem))
                } else if let empty = section.empty {
                    Text(empty.title).roveText(RoveType.title)
                    BodyText(empty.body)
                    BodyText("This early version cannot connect to a server or read local files yet.")
                }
            }
        }
    }

    private func advice(_ problem: StorageProblem?) -> LocalizedStringKey {
        switch problem {
        case .newerSchema:
            "It was made by a newer version of Rove. Update the app to use it. Nothing was changed."
        case .full:
            "There is no space left on this device. Free some space and start Rove again."
        case .corrupt:
            "The library file on this device is damaged."
        default:
            "Start Rove again. If it keeps happening, restart your device."
        }
    }
}
