//! The library views as lists: the setting that says which are, the toolbar
//! button and menu that change it and what every list shares.

use nokkvi_data::types::{library_lists::LibraryList, name_set::Named as _};

use crate::{test_helpers::test_app, views::settings::items::SettingValue};

/// A badge of Show as a List turns that view alone, and its Settings row is
/// built again to show it.
#[test]
fn a_badge_of_show_as_a_list_turns_its_view() {
    let mut app = test_app();
    for &view in LibraryList::ALL {
        for list in [true, false] {
            app.settings_page.config_dirty = false;
            let badge = view.setting_key().to_string();
            let _ = app.handle_settings_general(badge, SettingValue::Bool(list));
            let lists: Vec<_> = LibraryList::ALL
                .iter()
                .copied()
                .filter(|each| app.settings.library_lists.has(*each))
                .collect();
            assert_eq!(lists, if list { vec![view] } else { vec![] });
            assert!(app.settings_page.config_dirty, "{view:?}");
        }
    }
}
