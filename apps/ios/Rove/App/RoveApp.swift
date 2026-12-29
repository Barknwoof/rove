import SwiftUI

@main
struct RoveApp: App {
    @State private var core = CoreHost()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(core)
                .task { await core.open() }
        }
    }
}
