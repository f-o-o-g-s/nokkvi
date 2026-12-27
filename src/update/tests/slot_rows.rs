//! What a press on a row drawn as a slot sends: each heart, star and link of
//! each view, on the second of its rows and on the row under an open one. The
//! same rows shown as lists have tests of their own (`songs_list` and its
//! neighbours).

use iced::{Element, Widget as _};
use nokkvi_data::types::{
    library_lists::LibraryList, name_set::Named, player_settings::QueueLayout,
};

use crate::{
    Nokkvi, View,
    app_message::Message,
    state::{SimilarSongsState, SimilarSource},
    test_helpers::*,
    widgets::base_slot_list_layout::ArtworkBleed,
};

const ROOM: (f32, f32) = (1400.0, 800.0);

/// Every view as Slots, with its links and its columns on and two rows in it:
/// `Song 1` by `ar1` on `al1`, `Song 2` by `ar2` on `al2`, and so on.
fn app() -> Nokkvi {
    let mut app = home_app();
    (app.window.width, app.window.height) = ROOM;
    for list in LibraryList::ALL {
        app.settings.library_lists.set(*list, false);
    }
    app.settings.queue_layout = QueueLayout::Slots;
    crate::theme::set_slot_text_links(true);

    let columns = &mut app.songs_page.column_visibility;
    (columns.stars, columns.album, columns.genre) = (true, true, true);
    app.artists_page.column_visibility.stars = true;
    app.playlists_page.column_visibility.stars = true;
    app.playlists_page.annotations = true;
    let columns = &mut app.queue_page.column_visibility;
    (columns.album, columns.genre) = (true, true);

    let two = [1_u32, 2];
    let id = |kind: &str, n: u32| format!("{kind}{n}");
    let library = &mut app.library;
    let songs = two.map(|n| {
        let mut song = make_song(&id("s", n), &id("Song ", n), &id("Artist ", n));
        song.album = id("Album ", n);
        song.album_id = Some(id("al", n));
        song.artist_id = Some(id("ar", n));
        song.genre = Some(id("Genre ", n));
        song.duration = 60 * n;
        song
    });
    library.songs.set_from_vec(songs.to_vec());
    let artists = two.map(|n| make_artist(&id("ar", n), &id("Artist ", n)));
    library.artists.set_from_vec(artists.to_vec());
    let genres = two.map(|n| make_genre(&id("g", n), &id("Genre ", n)));
    library.genres.set_from_vec(genres.to_vec());
    let playlists = two.map(|n| make_playlist(&id("p", n), &id("Playlist ", n)));
    library.playlists.set_from_vec(playlists.to_vec());
    let queued = two.map(|n| {
        let title = id("Song ", n);
        let mut row = make_queue_song(&id("s", n), &title, &id("Artist ", n), &id("Album ", n));
        row.album_id = id("al", n);
        row.artist_id = id("ar", n);
        row.genre = id("Genre ", n);
        row.duration = id("", n) + ":00";
        row
    });
    library.queue_songs = queued.to_vec().into();
    let similar = two.map(|n| {
        let song = serde_json::json!({
            "id": id("s", n), "title": id("Song ", n), "artist": "", "album": "",
            "duration": 60 * n,
        });
        serde_json::from_value(song).expect("a song")
    });
    app.similar_songs = Some(SimilarSongsState {
        songs: similar.to_vec().into(),
        source: SimilarSource::SimilarTo("a seed".into()),
        loading: false,
    });
    app
}

/// What clicks from edge to edge through the row's `text` send, each once and
/// without the row's own (they move the cursor): its links and its menu, and
/// beside them its stars and its heart.
fn presses(
    renderer: &iced::Renderer,
    view: Element<'_, Message>,
    text: &str,
) -> (Vec<String>, Vec<String>) {
    let mut sent = Vec::new();
    for message in Hand::new(renderer, view, ROOM).across(Some(text)) {
        let said = format!("{message:?}").replace('"', "");
        if !said.contains("SlotList(") && !sent.contains(&said) {
            sent.push(said);
        }
    }
    sent.into_iter().partition(|said| !said.contains("(Click"))
}

/// The five stars and the heart of row 1.
fn stars_and_heart(view: &str) -> Vec<String> {
    (1..=5)
        .map(|star| format!("{view}(ClickSetRating(1, {star}))"))
        .chain([format!("{view}(ClickToggleStar(1))")])
        .collect()
}

#[tokio::test]
async fn a_slots_links_stars_and_heart_are_its_own_rows() {
    let renderer = software_renderer().await;
    let mut app = app();
    let mut row = |view: View, text: &str| {
        app.current_view = view;
        app.resync_slot_counts();
        presses(&renderer, app.page_content(view, ArtworkBleed::NONE), text)
    };

    // Two lines of text, with the stars and the heart level with the time.
    let info = [
        (View::Songs, "Songs", "GetInfo"),
        (View::Queue, "Queue", "Library(GetInfo)"),
    ];
    for (view, says, info) in info {
        assert_eq!(row(view, "2:00").1, stars_and_heart(says));
        let title = [
            format!("{says}(ContextMenuAction(1, {info}))"),
            format!("{says}(NavigateAndExpandAlbum(al2))"),
        ];
        assert_eq!(row(view, "Song 2").0, title);
        let under_it = [
            format!("{says}(NavigateAndExpandArtist(ar2))"),
            format!("{says}(NavigateAndExpandGenre(Genre 2))"),
        ];
        assert_eq!(row(view, "Artist 2").0, under_it);
    }

    let (links, marks) = row(View::Artists, "Artist 2");
    let expected = ["ContextMenuAction(1, GetInfo)", "FocusAndExpand(1)"];
    assert_eq!(links, expected.map(|sent| format!("Artists({sent})")));
    assert_eq!(marks, stars_and_heart("Artists"));

    let (links, marks) = row(View::Genres, "Genre 2");
    let expected = [
        "FocusAndExpand(1)",
        "NavigateAndFilter(Songs, GenreId { id: g2, name: Genre 2 })",
    ];
    assert_eq!(links, expected.map(|sent| format!("Genres({sent})")));
    assert!(marks.is_empty(), "a genre has none: {marks:?}");

    let (links, marks) = row(View::Playlists, "Playlist 2");
    assert_eq!(
        links,
        ["Playlists(PlaylistContextAction(1, Library(GetInfo)))"]
    );
    assert_eq!(marks, stars_and_heart("Playlists"));

    let similar = app.similar_page.view(app.build_similar_view_data());
    let similar = similar.map(Message::Similar).boxed();
    let (_, marks) = presses(&renderer, similar, "2:00");
    assert_eq!(marks, ["Similar(ClickToggleStar(1))"]);
}

/// An open row's album or song stands under it as row 1: its heart, its name
/// and its artist are its own, not those of the row it is in.
#[tokio::test]
async fn the_row_under_an_open_one_has_its_own_heart_and_links() {
    let renderer = software_renderer().await;
    let mut app = app();
    let mut album = make_album("al9", "The Album", "The Artist");
    album.artist_id = "ar9".into();
    let mut song = make_song("s9", "The Song", "The Artist");
    song.artist_id = Some("ar9".into());
    let open = &mut app.artists_page.expansion;
    open.expanded_id = Some("ar1".into());
    open.children = vec![album.clone().into()].into();
    let open = &mut app.genres_page.expansion;
    open.expanded_id = Some("g1".into());
    open.children = vec![album].into();
    let open = &mut app.playlists_page.expansion;
    open.expanded_id = Some("p1".into());
    open.children = vec![song].into();

    let album = Some("NavigateAndExpandAlbum(al9)");
    let artist = Some("NavigateAndExpandArtist(ar9)");
    for (view, name, name_opens, artist_opens) in [
        // An artist's album says no artist.
        (View::Artists, "The Album", album, None),
        (View::Genres, "The Album", album, artist),
        (View::Playlists, "The Song", None, artist),
    ] {
        app.current_view = view;
        app.resync_slot_counts();
        let sent = |text| presses(&renderer, app.page_content(view, ArtworkBleed::NONE), text);
        let said = |sent: Option<&str>| -> Vec<String> {
            sent.iter()
                .map(|sent| format!("{view:?}({sent})"))
                .collect()
        };
        // Its number stands level with its heart.
        assert_eq!(sent("1.1").1, said(Some("ClickToggleStar(1)")), "{view:?}");
        assert_eq!(sent(name).0, said(name_opens), "{view:?}");
        if artist_opens.is_some() {
            assert_eq!(sent("The Artist").0, said(artist_opens), "{view:?}");
        }
    }
}
