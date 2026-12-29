import SwiftUI

/// The same sections, in the same order, as in the Android and desktop apps.
enum RoveSection: String, CaseIterable, Identifiable {
    case home, search
    case albums, artists, songs, genres, playlists, favourites, recentlyAdded
    case recentlyPlayed, statistics, discovery
    case servers, settings, about

    var id: Self { self }

    struct Group: Identifiable {
        /// Absent for the first group.
        let title: LocalizedStringKey?
        let sections: [RoveSection]

        var id: RoveSection? { sections.first }
    }

    static var groups: [Group] {
        [
            Group(title: nil, sections: [.home, .search]),
            Group(
                title: "Library",
                sections: [.albums, .artists, .songs, .genres, .playlists, .favourites, .recentlyAdded]
            ),
            Group(title: "Listening", sections: [.recentlyPlayed, .statistics, .discovery]),
            Group(title: "Rove", sections: [.servers, .settings, .about]),
        ]
    }

    var title: LocalizedStringKey {
        switch self {
        case .home: "Home"
        case .search: "Search"
        case .albums: "Albums"
        case .artists: "Artists"
        case .songs: "Songs"
        case .genres: "Genres"
        case .playlists: "Playlists"
        case .favourites: "Favourites"
        case .recentlyAdded: "Recently added"
        case .recentlyPlayed: "Recently played"
        case .statistics: "Statistics"
        case .discovery: "Discovery"
        case .servers: "Servers"
        case .settings: "Settings"
        case .about: "About"
        }
    }

    /// The name of an SF Symbol.
    var icon: String {
        switch self {
        case .home: "house"
        case .search: "magnifyingglass"
        case .albums: "square.stack"
        case .artists: "music.mic"
        case .songs: "music.note"
        case .genres: "guitars"
        case .playlists: "music.note.list"
        case .favourites: "heart"
        case .recentlyAdded: "calendar.badge.plus"
        case .recentlyPlayed: "clock.arrow.circlepath"
        case .statistics: "chart.bar"
        case .discovery: "sparkles"
        case .servers: "server.rack"
        case .settings: "gearshape"
        case .about: "info.circle"
        }
    }

    /// What a section shows while there is no music. Absent for those with a screen of their own.
    var empty: (title: LocalizedStringKey, body: LocalizedStringKey)? {
        switch self {
        case .home:
            ("No music yet", "Home is where your music will be waiting, artwork first.")
        case .search:
            ("Nothing to search yet", "Search will cover every track, album and artist in your library.")
        case .albums:
            ("No albums yet", "Albums from all your music sources will appear here.")
        case .artists:
            ("No artists yet", "Everyone in your library will be listed here.")
        case .songs:
            ("No songs yet", "Every track in your library will be listed here.")
        case .genres:
            ("No genres yet", "Genres will come from the tags in your music.")
        case .playlists:
            ("No playlists yet", "Your playlists, and those from your servers, will appear here.")
        case .favourites:
            ("No favourites yet", "Music you mark as a favourite will be kept here.")
        case .recentlyAdded:
            ("Nothing added yet", "New arrivals in your library will appear here.")
        case .recentlyPlayed:
            ("Nothing played yet", "What you listen to will be listed here.")
        case .statistics:
            ("No statistics yet", "Statistics will grow from what you play, and are counted on this device.")
        case .discovery:
            ("Nothing to discover yet", "Discovery will find music in your own library that you have not heard.")
        case .servers:
            ("No servers yet", "The music servers you connect will be managed here.")
        case .settings, .about:
            nil
        }
    }
}
