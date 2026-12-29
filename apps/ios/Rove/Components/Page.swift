import SwiftUI

/// The scrolling body of a section, left aligned.
struct Page<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: RoveSpacing.xxl) {
                content
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(RoveSpacing.lg)
        }
        .background(Color(RoveColours.surfaceBase))
    }
}

/// A heading and what belongs to it.
struct PageGroup<Content: View>: View {
    let title: LocalizedStringKey
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: RoveSpacing.sm) {
            Text(title)
                .roveText(RoveType.heading)
                .accessibilityAddTraits(.isHeader)
            content
        }
    }
}

struct BodyText: View {
    let text: LocalizedStringKey

    init(_ text: LocalizedStringKey) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .roveText(RoveType.body, RoveColours.textSecondary)
            .frame(maxWidth: RoveSize.reading, alignment: .leading)
    }
}
