package app.rove.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import app.rove.R

/** What a section shows while there is no music. */
data class EmptyText(@StringRes val title: Int, @StringRes val body: Int)

/** The same sections, in the same order, as the desktop sidebar (apps/desktop/ui/sections.slint). */
enum class Section(
    @StringRes val title: Int,
    @DrawableRes val icon: Int,
    /** Null for the sections with a screen of their own. */
    val empty: EmptyText?,
    /** The heading above the first section of a group. */
    @StringRes val group: Int? = null,
) {
    Home(
        title = R.string.section_home,
        icon = R.drawable.ic_home,
        empty = EmptyText(R.string.empty_home_title, R.string.empty_home_body),
    ),
    Search(
        title = R.string.section_search,
        icon = R.drawable.ic_search,
        empty = EmptyText(R.string.empty_search_title, R.string.empty_search_body),
    ),
    Albums(
        title = R.string.section_albums,
        icon = R.drawable.ic_albums,
        empty = EmptyText(R.string.empty_albums_title, R.string.empty_albums_body),
        group = R.string.group_library,
    ),
    Artists(
        title = R.string.section_artists,
        icon = R.drawable.ic_artists,
        empty = EmptyText(R.string.empty_artists_title, R.string.empty_artists_body),
    ),
    Songs(
        title = R.string.section_songs,
        icon = R.drawable.ic_songs,
        empty = EmptyText(R.string.empty_songs_title, R.string.empty_songs_body),
    ),
    Genres(
        title = R.string.section_genres,
        icon = R.drawable.ic_genres,
        empty = EmptyText(R.string.empty_genres_title, R.string.empty_genres_body),
    ),
    Playlists(
        title = R.string.section_playlists,
        icon = R.drawable.ic_playlists,
        empty = EmptyText(R.string.empty_playlists_title, R.string.empty_playlists_body),
    ),
    Favourites(
        title = R.string.section_favourites,
        icon = R.drawable.ic_favourites,
        empty = EmptyText(R.string.empty_favourites_title, R.string.empty_favourites_body),
    ),
    RecentlyAdded(
        title = R.string.section_recently_added,
        icon = R.drawable.ic_recently_added,
        empty = EmptyText(R.string.empty_recently_added_title, R.string.empty_recently_added_body),
    ),
    RecentlyPlayed(
        title = R.string.section_recently_played,
        icon = R.drawable.ic_recently_played,
        empty = EmptyText(R.string.empty_recently_played_title, R.string.empty_recently_played_body),
        group = R.string.group_listening,
    ),
    Statistics(
        title = R.string.section_statistics,
        icon = R.drawable.ic_statistics,
        empty = EmptyText(R.string.empty_statistics_title, R.string.empty_statistics_body),
    ),
    Discovery(
        title = R.string.section_discovery,
        icon = R.drawable.ic_discovery,
        empty = EmptyText(R.string.empty_discovery_title, R.string.empty_discovery_body),
    ),
    Servers(
        title = R.string.section_servers,
        icon = R.drawable.ic_servers,
        empty = EmptyText(R.string.empty_servers_title, R.string.empty_servers_body),
        group = R.string.group_rove,
    ),
    Settings(title = R.string.section_settings, icon = R.drawable.ic_settings, empty = null),
    About(title = R.string.section_about, icon = R.drawable.ic_about, empty = null),
}
