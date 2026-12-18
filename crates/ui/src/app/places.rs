//! Where to come back to: the page the Search tab was left on, and what was
//! open under settings opened from a quick settings sheet.

use super::App;
use super::preview::DetailPage;
use super::shows::ShowsState;
use crate::input::Key;
use crate::screen::Screen;
use crate::settings::{Category, Item, SettingsState};
use crate::{OverlayKind, RailItem};

/// The pages open on the Search tab when another tab was picked.
pub(super) struct ParkedSearch {
    pages: Vec<DetailPage>,
    back: Screen,
    shows: Option<ShowsState>,
}

/// What settings opened from a sheet go back to.
pub(super) struct SheetPlace {
    screen: Screen,
    sheet: OverlayKind,
    focus: usize,
    under: Option<usize>,
    settings: SettingsState,
    opened: Category,
}

impl App {
    /// Remembers what the Search tab shows before another tab takes over.
    pub(super) fn leave_tab(&mut self, to: RailItem) {
        if self.screen == Screen::Player && to != RailItem::Settings {
            self.leave_screen();
        }
        let from = self
            .sheet_places
            .first()
            .map_or(self.screen, |place| match place.screen {
                Screen::Player => self.view.back_to,
                screen => screen,
            });
        self.sheet_places.clear();
        let stays = to == RailItem::Search && self.rail_item() == to;
        if stays || self.rail_of(from, 0) != RailItem::Search {
            return;
        }
        if from == Screen::Search {
            self.search.resume = true;
            return;
        }
        let back = self.detail_root(from);
        let mut pages = match from {
            Screen::Shows => Vec::new(),
            _ => std::mem::take(&mut self.detail_history),
        };
        pages.extend(self.take_detail(from));
        let shows = if back == Screen::Shows {
            self.shows.take()
        } else {
            None
        };
        self.search_parked = Some(ParkedSearch { pages, back, shows });
    }

    /// Opens the page the Search tab was left on.
    pub(super) fn resume_search(&mut self) -> bool {
        if self.rail_item() == RailItem::Search {
            return false;
        }
        let Some(parked) = self.search_parked.take() else {
            return false;
        };
        self.leave_screen();
        self.detail_history = parked.pages;
        if parked.shows.is_some() {
            self.shows = parked.shows;
        }
        if self.restore_detail(parked.back) {
            return true;
        }
        let listed = parked.back == Screen::Shows;
        if listed {
            self.screen = Screen::Shows;
            self.show_screen();
        }
        listed
    }

    /// Opens a settings page that goes back to the open sheet.
    pub(super) fn open_settings_from_sheet(&mut self, category: Category, item: Option<Item>) {
        let sheet = self.sheet();
        let (focus, under) = (self.modals.sheet_focus, self.modals.sheet_under);
        let screen = match self.screen {
            Screen::Player => Screen::Player,
            screen if self.rail_item() == RailItem::Settings => {
                if screen == Screen::Wifi {
                    self.leave_wifi();
                }
                Screen::Settings
            }
            screen => screen,
        };
        let settings = std::mem::replace(
            &mut self.settings,
            SettingsState::new(self.energy.backlight.is_some(), self.data.on_stick()),
        );
        let mut places = std::mem::take(&mut self.sheet_places);
        places.push(SheetPlace {
            screen,
            sheet,
            focus,
            under,
            settings,
            opened: category,
        });
        self.open_settings_at(category, item);
        self.sheet_places = places;
    }

    /// Back on the page a sheet opened, not on one picked afterwards.
    pub(super) fn leaves_sheet_page(&self, key: Key) -> bool {
        matches!(key, Key::Escape | Key::Backspace)
            && self.settings.device.is_none()
            && self.settings.pad.is_none()
            && self
                .sheet_places
                .last()
                .is_some_and(|place| place.opened == self.settings.category())
    }

    /// Goes back from settings to the sheet that opened them.
    pub(super) fn back_to_sheet(&mut self) {
        let Some(place) = self.sheet_places.pop() else {
            return;
        };
        self.settings = place.settings;
        match place.screen {
            Screen::Player if self.parked() => self.unpark(),
            screen => {
                let screen = match screen {
                    Screen::Player => self.view.back_to,
                    screen => screen,
                };
                self.screen = self.still_open(screen);
                if self.screen == Screen::Home {
                    self.rebuild_home();
                }
                self.show_screen();
            }
        }
        self.open_status_sheet(place.sheet);
        self.modals.sheet_focus = place.focus;
        self.modals.sheet_under = place.under;
        self.sync_sheet();
    }

    fn still_open(&self, screen: Screen) -> Screen {
        let open = match screen {
            Screen::Series => self.series.is_some(),
            Screen::Preview => self.preview.is_some(),
            Screen::Shows => self.shows.is_some(),
            Screen::Browser => self.browser.is_some(),
            _ => true,
        };
        if open { screen } else { Screen::Home }
    }
}
