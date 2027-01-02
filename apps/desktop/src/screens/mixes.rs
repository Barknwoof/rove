//! Shows the playlists that Rove makes as rows of a list. The words are in `ui/mixes.slint`.

use rove_app::MixRow;
use slint::{ComponentHandle as _, SharedString};

use crate::ui::{MainWindow, MixKind, Mixes};

/// The title of a mix, and a line that says what it is.
pub(super) fn words(window: &MainWindow, mix: &MixRow) -> (SharedString, SharedString) {
    let (kind, year) = match mix.kind {
        rove_app::MixKind::ForYou => (MixKind::ForYou, 0),
        rove_app::MixKind::OnRepeat => (MixKind::OnRepeat, 0),
        rove_app::MixKind::Discovery => (MixKind::Discovery, 0),
        rove_app::MixKind::RecentlyAdded => (MixKind::RecentlyAdded, 0),
        rove_app::MixKind::ForgottenFavourites => (MixKind::ForgottenFavourites, 0),
        rove_app::MixKind::MostPlayed => (MixKind::MostPlayed, 0),
        rove_app::MixKind::UnfinishedAlbums => (MixKind::UnfinishedAlbums, 0),
        rove_app::MixKind::RandomAlbums => (MixKind::RandomAlbums, 0),
        rove_app::MixKind::Artist(_) => (MixKind::Artist, 0),
        rove_app::MixKind::Genre(_) => (MixKind::Genre, 0),
        rove_app::MixKind::Decade(year) => (MixKind::Decade, year),
    };
    let mixes = window.global::<Mixes>();
    let subject = SharedString::from(&mix.subject);
    let title = mixes.invoke_title(kind, subject.clone(), year);
    (title, mixes.invoke_detail(kind, subject))
}
