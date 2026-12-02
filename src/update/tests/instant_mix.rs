//! Instant Mix: the ask changes nothing, the landing plays or explains.
//!
//! `start_instant_mix` only raises the busy flag and the sticky toast;
//! `InstantMixMessage::Resolved` runs the play prologue for a mix that is
//! still wanted, and leaves the queue's context, a station and the header
//! alone for one that found nothing, failed or was outrun.

use nokkvi_data::{
    backend::instant_mix::{NO_SEEDS_ERROR, NOTHING_SIMILAR_ERROR, requests_failed_error},
    types::{batch::BatchItem, error::NokkviError, toast::ToastLevel, trawl::TrawlSeed},
};

use crate::{
    Nokkvi, View,
    app_message::{
        InstantMixMessage, Message, MixOutcome, MixRequest, MixSeeds, MixTicket, NavigationMessage,
        ToastMessage,
    },
    state::ActivePlayback,
    test_helpers::{make_playlist, make_queue_song, make_song, seed_radio_playback, test_app},
    update::instant_mix::{ALREADY_BUILDING_TOAST, BUILDING_TOAST_KEY, OUTRUN_TOAST},
};

fn album_request() -> MixRequest {
    MixRequest::from_seeds(vec![TrawlSeed::from_album("al1", "Blue Train", "Coltrane")])
        .expect("one seed")
}

fn some_playlist_context() -> crate::state::ActivePlaylistContext {
    crate::state::ActivePlaylistContext::from_playlist(&make_playlist("p1", "Old Playlist"))
}

fn mix_songs(n: usize) -> Vec<nokkvi_data::types::song::Song> {
    (0..n)
        .map(|i| make_song(&format!("m{i}"), &format!("Mix {i}"), "Band").into())
        .collect()
}

/// A queue song playing (not paused, queue mode), as `instant_mix_playing`
/// reads it.
fn play_queue_song(app: &mut Nokkvi, id: &str, title: &str) {
    let row = make_queue_song(id, title, "Artist", "Album");
    app.queue_current.entry_id = Some(row.entry_id);
    app.library.queue_songs = vec![row];
    app.playback.playing = true;
    app.playback.paused = false;
    app.active_playback = ActivePlayback::Queue;
}

/// A resolved mix of `n` songs with no lead.
fn landed_mix(n: usize) -> MixOutcome {
    MixOutcome::Songs {
        lead: None,
        songs: mix_songs(n),
    }
}

fn building_toast(app: &Nokkvi) -> Option<String> {
    app.toast
        .toasts
        .iter()
        .find(|t| t.key.as_deref() == Some(BUILDING_TOAST_KEY))
        .map(|t| t.message.clone())
}

fn last_toast(app: &Nokkvi) -> (String, ToastLevel) {
    let toast = app.toast.toasts.back().expect("a toast");
    (toast.message.clone(), toast.level)
}

fn resolved(app: &mut Nokkvi, ticket: MixTicket, outcome: MixOutcome) {
    let _ = app.handle_instant_mix_message(InstantMixMessage::Resolved { ticket, outcome });
}

/// Start a mix on a station with a Playing From header up, and hand back
/// the ticket its landing carries.
fn ask_on_a_station(app: &mut Nokkvi) -> MixTicket {
    seed_radio_playback(app);
    app.active_playlist_info = Some(some_playlist_context());
    let request = album_request();
    let ticket = app.mix_ticket(&request);
    let _ = app.start_instant_mix(request);
    ticket
}

// ---- The ask ---------------------------------------------------------------

#[test]
fn the_ask_raises_the_flag_and_the_toast_and_touches_nothing_else() {
    let mut app = test_app();
    ask_on_a_station(&mut app);

    assert!(app.harbour.instant_mix_building, "one build runs");
    assert_eq!(
        building_toast(&app).as_deref(),
        Some("Building an Instant Mix like 'Blue Train'…")
    );
    assert!(
        matches!(app.active_playback, ActivePlayback::Radio(_)),
        "no play prologue yet: the station is still what plays"
    );
    assert!(
        app.active_playlist_info.is_some(),
        "the Playing From header stays until the mix replaces the queue"
    );
}

#[test]
fn a_second_ask_while_one_builds_only_says_so() {
    let mut app = test_app();
    let _ = app.start_instant_mix(album_request());
    let attempt = app.playback.play_attempt.current();

    let _ = app.start_instant_mix(
        MixRequest::from_seeds(vec![TrawlSeed::from_artist("ar1", "Coltrane")]).expect("seed"),
    );

    assert_eq!(last_toast(&app).0, ALREADY_BUILDING_TOAST);
    assert_eq!(
        building_toast(&app).as_deref(),
        Some("Building an Instant Mix like 'Blue Train'…"),
        "still the first build's toast"
    );
    assert_eq!(app.playback.play_attempt.current(), attempt);
}

#[test]
fn an_ask_with_no_seeds_builds_nothing() {
    let mut app = test_app();
    let _ = app.start_instant_mix(MixRequest {
        seeds: MixSeeds::Items(Vec::new()),
        like: "nothing".into(),
        lead_with_seed: true,
    });
    assert!(!app.harbour.instant_mix_building);
    assert_eq!(last_toast(&app).0, NO_SEEDS_ERROR);
}

#[test]
fn only_the_song_playing_now_keeps_playing() {
    let mut app = test_app();
    play_queue_song(&mut app, "q1", "Night Drive");

    // The playing song, asked about from the queue or from a library row.
    let from_queue = MixRequest::for_queue_song("q1".into(), "Night Drive");
    assert!(app.mix_ticket(&from_queue).keeps_playing);
    let song: nokkvi_data::types::song::Song = make_song("q1", "Night Drive", "Artist").into();
    let from_library = MixRequest::from_seeds(vec![TrawlSeed::from_song(song)]).expect("seed");
    assert!(app.mix_ticket(&from_library).keeps_playing);

    // Another song, an album, or the playing song among others: a fresh queue.
    let other = MixRequest::for_queue_song("q2".into(), "Other");
    assert!(!app.mix_ticket(&other).keeps_playing);
    assert!(!app.mix_ticket(&album_request()).keeps_playing);
    let two = MixRequest {
        seeds: MixSeeds::QueueSongs(vec!["q1".into(), "q2".into()]),
        like: "2 songs".into(),
        lead_with_seed: true,
    };
    assert!(!app.mix_ticket(&two).keeps_playing);
    assert!(
        !app.mix_ticket(&from_queue).resume,
        "it plays already: nothing to resume"
    );
}

#[test]
fn a_paused_song_keeps_its_place_and_is_resumed() {
    // Restarted from 0:00 it would lose its position, and count as a new play.
    let mut app = test_app();
    play_queue_song(&mut app, "q1", "Night Drive");
    app.playback.playing = false;
    app.playback.paused = true;

    let ticket = app.mix_ticket(&MixRequest::for_queue_song("q1".into(), "Night Drive"));
    assert!(ticket.keeps_playing, "the queue's current song, paused");
    assert!(ticket.resume, "the ask means play");

    // Stopped, nothing is loaded to keep: the mix starts the song afresh.
    app.playback.paused = false;
    let ticket = app.mix_ticket(&MixRequest::for_queue_song("q1".into(), "Night Drive"));
    assert!(!ticket.keeps_playing);
    assert!(!ticket.resume);

    // On a station the queue's resting song is not what plays.
    play_queue_song(&mut app, "q1", "Night Drive");
    seed_radio_playback(&mut app);
    let ticket = app.mix_ticket(&MixRequest::for_queue_song("q1".into(), "Night Drive"));
    assert!(!ticket.keeps_playing);
}

#[test]
fn a_landing_keeps_the_current_row_or_starts_afresh() {
    use crate::update::instant_mix::{CurrentSong, MixLanding, mix_landing};

    let mut app = test_app();
    let ticket = |app: &Nokkvi| app.mix_ticket(&MixRequest::for_queue_song("x".into(), "X"));
    let current = |id: &str, paused: bool| CurrentSong {
        id: id.into(),
        paused,
    };

    // Asked about another song; nothing of it plays when the mix lands.
    let fresh = ticket(&app);
    assert_eq!(
        mix_landing(&fresh, Some("x"), Some(&current("w", false))),
        MixLanding::Fresh
    );
    assert_eq!(mix_landing(&fresh, Some("x"), None), MixLanding::Fresh);
    // No lead (an album, a selection): always a fresh queue.
    assert_eq!(
        mix_landing(&fresh, None, Some(&current("w", false))),
        MixLanding::Fresh
    );
    // The lead started on its own while the mix was built (it was the next
    // row): restarting it would cut it off mid-song.
    assert_eq!(
        mix_landing(&fresh, Some("x"), Some(&current("x", false))),
        MixLanding::KeepCurrent { resume: false }
    );
    // The lead is the current row but paused: keep its position, play.
    assert_eq!(
        mix_landing(&fresh, Some("x"), Some(&current("x", true))),
        MixLanding::KeepCurrent { resume: true }
    );

    // Asked about the playing song: whatever plays by now stays.
    play_queue_song(&mut app, "x", "X");
    let keeps = ticket(&app);
    assert_eq!(
        mix_landing(&keeps, Some("x"), Some(&current("y", false))),
        MixLanding::KeepCurrent { resume: false }
    );
    // Playing at the ask, paused since: the pause is the newer word.
    assert_eq!(
        mix_landing(&keeps, Some("x"), Some(&current("x", true))),
        MixLanding::KeepCurrent { resume: false }
    );

    // Asked about the paused song: resumed, if it is still paused.
    app.playback.playing = false;
    app.playback.paused = true;
    let resumes = ticket(&app);
    assert_eq!(
        mix_landing(&resumes, Some("x"), Some(&current("x", true))),
        MixLanding::KeepCurrent { resume: true }
    );
    assert_eq!(
        mix_landing(&resumes, Some("x"), Some(&current("x", false))),
        MixLanding::KeepCurrent { resume: false },
        "the user pressed Play meanwhile"
    );
}

#[tokio::test(start_paused = true)]
async fn a_build_that_never_answers_is_given_up() {
    use crate::update::instant_mix::{MIX_BUILD_BUDGET, within_budget};

    let started = tokio::time::Instant::now();
    let err = within_budget(std::future::pending::<anyhow::Result<()>>())
        .await
        .expect_err("a server that accepts and never answers");
    assert_eq!(started.elapsed(), MIX_BUILD_BUDGET);
    assert!(
        matches!(MixOutcome::of(Err(err)), MixOutcome::Failed(reason) if reason.contains("60 s")),
        "an ordinary failure: the busy flag clears and the toast says why"
    );

    let quick = within_budget(async { Ok::<_, anyhow::Error>(7) }).await;
    assert_eq!(quick.expect("in time"), 7);
}

#[test]
fn the_ticket_remembers_where_the_user_asked() {
    let mut app = test_app();
    app.current_view = View::Albums;
    seed_radio_playback(&mut app);
    let ticket = app.mix_ticket(&album_request());
    assert_eq!(ticket.asked_from, View::Albums);
    assert_eq!(ticket.like, "'Blue Train'");
    assert_eq!(
        ticket.station.as_deref(),
        Some("http://example.invalid/stream")
    );
    assert_eq!(ticket.play_attempt, app.playback.play_attempt.current());
}

// ---- The landing -----------------------------------------------------------

#[test]
fn a_mix_that_lands_runs_the_play_prologue_then() {
    let mut app = test_app();
    let ticket = ask_on_a_station(&mut app);

    resolved(&mut app, ticket, landed_mix(3));

    assert!(building_toast(&app).is_none(), "the build is over");
    assert!(
        matches!(app.active_playback, ActivePlayback::Queue),
        "the play prologue ran: the station hands over to the queue"
    );
    assert!(
        app.active_playlist_info.is_none(),
        "the old Playing From header goes with the queue it named"
    );
    assert!(
        app.harbour.instant_mix_building,
        "busy until the play itself settles"
    );
}

#[test]
fn a_mix_that_finds_nothing_leaves_everything_as_it_was() {
    let mut app = test_app();
    let ticket = ask_on_a_station(&mut app);

    resolved(&mut app, ticket, MixOutcome::NothingFound);

    assert!(!app.harbour.instant_mix_building);
    assert!(building_toast(&app).is_none());
    assert_eq!(
        last_toast(&app),
        (
            "No songs like 'Blue Train' found".to_string(),
            ToastLevel::Warning
        )
    );
    assert!(matches!(app.active_playback, ActivePlayback::Radio(_)));
    assert!(app.active_playlist_info.is_some());
}

#[test]
fn a_mix_that_fails_says_why_and_leaves_everything_as_it_was() {
    let mut app = test_app();
    let ticket = ask_on_a_station(&mut app);

    resolved(
        &mut app,
        ticket,
        MixOutcome::of(Err(requests_failed_error(3))),
    );

    assert!(!app.harbour.instant_mix_building);
    assert!(building_toast(&app).is_none());
    assert_eq!(
        last_toast(&app),
        (
            "Failed to build Instant Mix: 3 requests to the server failed and no songs were found"
                .to_string(),
            ToastLevel::Error
        )
    );
    assert!(matches!(app.active_playback, ActivePlayback::Radio(_)));
    assert!(app.active_playlist_info.is_some());
}

#[test]
fn a_rejected_session_clears_the_build() {
    let mut app = test_app();
    let ticket = ask_on_a_station(&mut app);
    resolved(&mut app, ticket, MixOutcome::SessionExpired);
    assert!(!app.harbour.instant_mix_building);
    assert!(building_toast(&app).is_none());
}

#[test]
fn a_mix_outrun_by_another_play_is_dropped() {
    let mut app = test_app();
    app.active_playlist_info = Some(some_playlist_context());
    let request = album_request();
    let ticket = app.mix_ticket(&request);
    let _ = app.start_instant_mix(request);

    // The user plays something else while the mix is built; that play set
    // its own header.
    app.guard_play_action();
    let attempt = app.playback.play_attempt.current();

    resolved(&mut app, ticket, landed_mix(3));

    assert!(!app.harbour.instant_mix_building);
    assert_eq!(
        last_toast(&app),
        (OUTRUN_TOAST.to_string(), ToastLevel::Info)
    );
    assert_eq!(
        app.playback.play_attempt.current(),
        attempt,
        "no play of its own"
    );
    assert!(
        app.active_playlist_info.is_some(),
        "the newer play's context is not reset"
    );
}

#[test]
fn a_mix_outrun_by_a_station_is_dropped() {
    let mut app = test_app();
    let request = album_request();
    let ticket = app.mix_ticket(&request);
    let _ = app.start_instant_mix(request);

    seed_radio_playback(&mut app);
    resolved(&mut app, ticket, landed_mix(3));

    assert!(!app.harbour.instant_mix_building);
    assert_eq!(last_toast(&app).0, OUTRUN_TOAST);
    assert!(
        matches!(app.active_playback, ActivePlayback::Radio(_)),
        "the station the user tuned in keeps playing"
    );
}

#[test]
fn a_mix_asked_for_on_a_station_still_plays_while_it_is_tuned_in() {
    let mut app = test_app();
    let ticket = ask_on_a_station(&mut app);
    assert!(app.mix_still_wanted(&ticket));
}

#[test]
fn the_landing_goes_to_the_queue_only_while_the_user_stayed() {
    let mut app = test_app();
    app.current_view = View::Albums;
    let ticket = app.mix_ticket(&album_request());

    let stayed = ticket.landed_message(View::Albums, false);
    let Message::Toast(ToastMessage::PushThen(toast, next)) = stayed else {
        panic!("a toast, then the Queue view");
    };
    assert_eq!(toast.message, "Playing an Instant Mix like 'Blue Train'");
    assert_eq!(toast.level, ToastLevel::Success);
    assert!(matches!(
        *next,
        Message::Navigation(NavigationMessage::SwitchView(View::Queue))
    ));

    let moved_on = ticket.landed_message(View::Settings, false);
    let Message::Toast(ToastMessage::PushThen(_, next)) = moved_on else {
        panic!("a toast, then a queue reload");
    };
    assert!(
        matches!(*next, Message::LoadQueue),
        "the user is not pulled out of the view they went to"
    );

    // Theater Mode shows the playing song, not a view: a landing leaves it up.
    let in_theater = ticket.landed_message(View::Albums, true);
    let Message::Toast(ToastMessage::PushThen(_, next)) = in_theater else {
        panic!("a toast, then a queue reload");
    };
    assert!(
        matches!(*next, Message::LoadQueue),
        "a view switch would end Theater Mode"
    );
}

// ---- Outcomes and names ----------------------------------------------------

#[test]
fn a_resolve_result_maps_to_its_outcome() {
    assert!(matches!(
        MixOutcome::of(Ok((None, mix_songs(2)))),
        MixOutcome::Songs { lead: None, songs } if songs.len() == 2
    ));
    let lead = mix_songs(1).remove(0);
    assert!(matches!(
        MixOutcome::of(Ok((Some(lead), mix_songs(2)))),
        MixOutcome::Songs { lead: Some(lead), .. } if lead.id == "m0"
    ));
    assert!(matches!(
        MixOutcome::of(Err(anyhow::anyhow!(NOTHING_SIMILAR_ERROR))),
        MixOutcome::NothingFound
    ));
    assert!(matches!(
        MixOutcome::of(Err(NokkviError::Unauthorized.into())),
        MixOutcome::SessionExpired
    ));
    assert!(matches!(
        MixOutcome::of(Err(anyhow::anyhow!(NO_SEEDS_ERROR))),
        MixOutcome::Failed(reason) if reason == NO_SEEDS_ERROR
    ));
}

#[test]
fn one_song_leads_its_mix_and_nothing_else_does() {
    use crate::update::instant_mix::{lone_song, mix_queue};

    let song = |id: &str| -> nokkvi_data::types::song::Song { make_song(id, id, "Band").into() };
    let row = |id: &str| BatchItem::Song(Box::new(song(id)));

    assert_eq!(
        lone_song(&[row("s1")], true).map(|s| s.id).as_deref(),
        Some("s1")
    );
    assert!(
        lone_song(&[row("s1"), row("s2")], true).is_none(),
        "a selection"
    );
    assert!(lone_song(&[BatchItem::Album("al1".into())], true).is_none());
    assert!(lone_song(&[], true).is_none());
    assert!(
        lone_song(&[row("s1")], false).is_none(),
        "a request that only says what the mix is like"
    );

    let ids = |queue: Vec<nokkvi_data::types::song::Song>| -> Vec<String> {
        queue.into_iter().map(|s| s.id).collect()
    };
    assert_eq!(
        ids(mix_queue(Some(song("s1")), mix_songs(2))),
        ["s1", "m0", "m1"],
        "the song, then the songs like it"
    );
    assert_eq!(ids(mix_queue(None, mix_songs(2))), ["m0", "m1"]);
}

#[test]
fn a_request_names_one_row_and_counts_several() {
    let album = |id: &str, name: &str| TrawlSeed::from_album(id, name, "Band");
    let like = |seeds| MixRequest::from_seeds(seeds).expect("seeds").like;

    assert_eq!(like(vec![album("a", "Blue Train")]), "'Blue Train'");
    assert_eq!(
        like(vec![album("a", "A"), album("b", "B"), album("c", "C")]),
        "3 albums"
    );
    assert_eq!(
        like(vec![
            TrawlSeed::from_artist("ar1", "One"),
            TrawlSeed::from_artist("ar2", "Two"),
        ]),
        "2 artists"
    );
    assert_eq!(
        like(vec![album("a", "A"), TrawlSeed::from_artist("ar1", "One")]),
        "2 items",
        "rows of different kinds"
    );
    assert!(MixRequest::from_seeds(Vec::new()).is_none());

    let request = MixRequest::from_seeds(vec![album("a", "A"), album("b", "B")]).expect("seeds");
    let MixSeeds::Items(items) = request.seeds else {
        panic!("library rows");
    };
    assert!(
        matches!(&items[..], [BatchItem::Album(a), BatchItem::Album(b)] if a == "a" && b == "b")
    );
    let queue = |rows: &[(&str, &str)]| {
        MixRequest::for_queue_rows(
            rows.iter()
                .map(|(id, title)| ((*id).to_string(), (*title).to_string()))
                .collect(),
        )
    };
    assert_eq!(
        queue(&[("q1", "Night Drive")]).expect("row").like,
        "'Night Drive'"
    );
    assert_eq!(
        queue(&[("q1", "A"), ("q2", "B")]).expect("rows").like,
        "2 songs"
    );
    assert!(queue(&[]).is_none());
}

#[test]
fn the_playing_track_mixes_from_the_queue_song_and_a_station_has_none() {
    let mut app = test_app();
    play_queue_song(&mut app, "q1", "Night Drive");
    app.scrobble.current_song_id = Some("q1".into());
    app.playback.title = "Night Drive".into();

    let _ = app.instant_mix_for_playing_track();
    assert_eq!(
        building_toast(&app).as_deref(),
        Some("Building an Instant Mix like 'Night Drive'…")
    );

    let mut app = test_app();
    seed_radio_playback(&mut app);
    app.scrobble.current_song_id = Some("q1".into());
    let _ = app.instant_mix_for_playing_track();
    assert!(!app.harbour.instant_mix_building);
    assert_eq!(last_toast(&app).0, "No track is currently playing");
}

#[test]
fn a_session_end_takes_the_building_toast_down() {
    let mut app = test_app();
    let _ = app.start_instant_mix(album_request());
    assert!(building_toast(&app).is_some());

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(
        building_toast(&app).is_none(),
        "its answer is dropped with the session, so nothing else would dismiss it"
    );
    assert!(!app.harbour.instant_mix_building);
}
