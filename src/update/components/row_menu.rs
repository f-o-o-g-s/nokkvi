//! A row menu's entry, run: the one place every view's `XAction::Row` lands.
//!
//! The view decides what the entry does (`views::row_menu::row_action`);
//! this runs it, the same for every view, so a new entry is one arm here
//! rather than one per view.

use iced::Task;

use crate::{
    Nokkvi,
    app_message::Message,
    views::row_menu::{FolderTarget, InfoTarget, RowAction},
    widgets::info_modal::InfoModalMessage,
};

impl Nokkvi {
    /// Run what a row-menu entry asked for, from any view.
    pub(crate) fn handle_row_action(&mut self, action: RowAction) -> Task<Message> {
        match action {
            // The menu's resolve cleared the selection already.
            RowAction::Play(payload) => self.play_batch_in_order_task(payload),
            RowAction::ShufflePlay(payload) => self.play_batch_task(payload, true),
            RowAction::AddToQueue(payload) => self.add_or_insert_batch_to_queue_task(payload),
            RowAction::AddToDefaultPlaylist(payload) => {
                self.handle_add_batch_to_playlist(payload, self.quick_add_target())
            }
            RowAction::AddToPlaylist(payload) => self.handle_add_batch_to_playlist(payload, None),
            RowAction::AddToMix(seeds) => self.add_seeds_to_mix(seeds),
            RowAction::InstantMix(request) => self.start_instant_mix(request),
            RowAction::ShowPlays(of) => self.show_plays_of(of),
            RowAction::ShowInfo(InfoTarget::Item(item)) => {
                self.handle_info_modal(InfoModalMessage::Open(item))
            }
            RowAction::ShowInfo(InfoTarget::Song(song_id)) => self.song_info_fetch_task(song_id),
            RowAction::ShowInFolder(FolderTarget::Album(album_id)) => {
                self.show_album_in_folder_task(album_id)
            }
            RowAction::ShowInFolder(FolderTarget::Path(path)) => self.handle_show_in_folder(path),
            RowAction::ShowInFolder(FolderTarget::Song(song_id)) => {
                self.show_song_in_folder_task(song_id)
            }
            RowAction::FindSimilar { id, seed_name } => self.handle_find_similar(id, seed_name),
            RowAction::TopSongs {
                artist_name,
                artist_id,
            } => self.handle_find_top_songs(artist_name, artist_id),
            RowAction::SimilarArtists(artist) => {
                self.open_similar_artists_modal(artist.id, artist.name)
            }
        }
    }
}
