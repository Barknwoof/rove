import SwiftUI

struct AboutView: View {
    @Environment(CoreHost.self) private var core

    var body: some View {
        Page {
            PageGroup(title: "Rove") {
                switch core.state {
                case .opening:
                    BodyText("Opening the library…")
                case .open(_, let version):
                    BodyText("Version \(version.version)")
                    BodyText("Library format \(version.schema)")
                case .failed:
                    BodyText("Your library could not be opened")
                }
                BodyText("A music player for your own library. This is an early test version.")
            }
        }
    }
}
