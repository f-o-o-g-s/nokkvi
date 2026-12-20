//! Where the queue's toolbar offers its playlist and server commands.
//!
//! On the Compact toolbar a playing playlist's name is a button whose menu
//! holds all of them, so the name has the room their icons took. Everywhere
//! else (the Full toolbar, a queue no playlist filled) the playlist's actions
//! are icon cells beside the identity and the server's pair hangs from the
//! sync button. [`command_places`] decides it for one frame, so no command
//! can lose its only place or be offered twice.

use super::QueueMessage;

/// A command the queue's toolbar offers for the playing playlist or for the
/// queue the server keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueueCommand {
    SavePlaylist,
    EditPlaylist,
    PushQueue,
    PullQueue,
}

impl QueueCommand {
    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::SavePlaylist => "assets/icons/save.svg",
            Self::EditPlaylist => "assets/icons/pencil-line.svg",
            Self::PushQueue => "assets/icons/arrow-up-to-line.svg",
            Self::PullQueue => "assets/icons/arrow-down-to-line.svg",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::SavePlaylist => "Save Queue as Playlist",
            Self::EditPlaylist => "Edit Playlist",
            Self::PushQueue => "Push to server",
            Self::PullQueue => "Pull from server",
        }
    }

    /// What a menu row says under the label: which queue a push or a pull
    /// replaces. Empty for a command that asks before it writes.
    pub(super) fn consequence(self) -> &'static str {
        match self {
            Self::SavePlaylist | Self::EditPlaylist => "",
            Self::PushQueue => "Replaces the queue saved on the server",
            Self::PullQueue => "Replaces your local queue",
        }
    }

    pub(super) fn message(self) -> QueueMessage {
        match self {
            Self::SavePlaylist => QueueMessage::QuickSavePlaylist,
            Self::EditPlaylist => QueueMessage::EditPlaylist,
            Self::PushQueue => QueueMessage::PushQueue,
            Self::PullQueue => QueueMessage::PullQueue,
        }
    }

    /// The row an action menu draws for this command.
    pub(super) fn menu_row(self) -> (Self, &'static str, &'static str, &'static str) {
        (self, self.icon(), self.label(), self.consequence())
    }
}

/// What decides the commands and where they go.
#[derive(Debug, Clone, Copy)]
pub(super) struct CommandState {
    /// The toolbar is the Compact strip.
    pub compact: bool,
    /// A playlist filled the queue, and whether it is a smart one. A smart
    /// playlist derives its tracks from rules, so saving the queue over one
    /// means nothing.
    pub playlist: Option<PlaylistKind>,
    /// The server keeps a queue this one can be pushed to and pulled from
    /// (off while a station plays: the position would be the stream's).
    pub server_queue: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaylistKind {
    Tracks,
    Smart,
}

/// The commands of one frame by place, each in its order there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct CommandPlaces {
    /// The menu under the playlist's name.
    pub name_menu: Vec<QueueCommand>,
    /// Icon cells beside the identity.
    pub cells: Vec<QueueCommand>,
    /// The sync button's menu; with nothing in it the button goes.
    pub sync_menu: Vec<QueueCommand>,
}

/// See the module docs.
pub(super) fn command_places(state: CommandState) -> CommandPlaces {
    let playlist = match state.playlist {
        None => vec![],
        Some(PlaylistKind::Smart) => vec![QueueCommand::EditPlaylist],
        Some(PlaylistKind::Tracks) => {
            vec![QueueCommand::SavePlaylist, QueueCommand::EditPlaylist]
        }
    };
    let server = if state.server_queue {
        vec![QueueCommand::PushQueue, QueueCommand::PullQueue]
    } else {
        vec![]
    };
    if state.compact && state.playlist.is_some() {
        let mut name_menu = playlist;
        name_menu.extend(server);
        return CommandPlaces {
            name_menu,
            ..CommandPlaces::default()
        };
    }
    CommandPlaces {
        cells: playlist,
        sync_menu: server,
        ..CommandPlaces::default()
    }
}

#[cfg(test)]
mod tests {
    use QueueCommand::{EditPlaylist, PullQueue, PushQueue, SavePlaylist};

    use super::*;

    fn places(compact: bool, playlist: Option<PlaylistKind>, server_queue: bool) -> CommandPlaces {
        command_places(CommandState {
            compact,
            playlist,
            server_queue,
        })
    }

    #[test]
    fn the_name_menu_lists_save_edit_then_the_servers_pair() {
        assert_eq!(
            places(true, Some(PlaylistKind::Tracks), true),
            CommandPlaces {
                name_menu: vec![SavePlaylist, EditPlaylist, PushQueue, PullQueue],
                ..CommandPlaces::default()
            }
        );
    }

    #[test]
    fn a_smart_playlists_menu_leaves_save_out() {
        assert_eq!(
            places(true, Some(PlaylistKind::Smart), true).name_menu,
            [EditPlaylist, PushQueue, PullQueue]
        );
    }

    #[test]
    fn no_server_queue_leaves_the_pair_out() {
        // A server without the extension, or a station playing.
        assert_eq!(
            places(true, Some(PlaylistKind::Tracks), false).name_menu,
            [SavePlaylist, EditPlaylist]
        );
        assert_eq!(
            places(true, Some(PlaylistKind::Smart), false).name_menu,
            [EditPlaylist]
        );
    }

    #[test]
    fn with_no_playlist_the_sync_button_keeps_the_pair() {
        assert_eq!(
            places(true, None, true),
            CommandPlaces {
                sync_menu: vec![PushQueue, PullQueue],
                ..CommandPlaces::default()
            }
        );
        assert_eq!(places(true, None, false), CommandPlaces::default());
    }

    #[test]
    fn the_full_toolbar_keeps_its_cells_and_its_sync_button() {
        assert_eq!(
            places(false, Some(PlaylistKind::Tracks), true),
            CommandPlaces {
                cells: vec![SavePlaylist, EditPlaylist],
                sync_menu: vec![PushQueue, PullQueue],
                ..CommandPlaces::default()
            }
        );
        assert_eq!(
            places(false, Some(PlaylistKind::Smart), false).cells,
            [EditPlaylist]
        );
    }

    /// Both styles offer the same commands, each in exactly one place.
    #[test]
    fn no_command_loses_its_only_place_or_shows_twice() {
        for playlist in [None, Some(PlaylistKind::Tracks), Some(PlaylistKind::Smart)] {
            for server_queue in [false, true] {
                let offered = |compact| {
                    let places = places(compact, playlist, server_queue);
                    let mut all = places.name_menu;
                    all.extend(places.cells);
                    all.extend(places.sync_menu);
                    all
                };
                let (compact, full) = (offered(true), offered(false));
                assert_eq!(compact, full, "{playlist:?}, server queue {server_queue}");
                for (index, command) in compact.iter().enumerate() {
                    assert!(!compact[..index].contains(command), "{command:?} twice");
                }
            }
        }
    }
}
