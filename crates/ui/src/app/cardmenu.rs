use std::path::PathBuf;

use miop_core::resume::{Progress, ResumeState, classify};
use miop_store::{WatchRecord, torrent_history};
use slint::{ComponentHandle, Image};

use super::menu::{MenuKey, menu_items, menu_key};
use super::{App, with_app};
use crate::art;
use crate::home::Cell;
use crate::input::Input;
use crate::screen::{Action, Screen};
use crate::{Browse, CardMenu};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Play,
    StartOver,
    Details,
    Watched,
    Remove,
}

pub(super) struct MenuState {
    play: Action,
    title: String,
    meta: String,
    record: Option<WatchRecord>,
    series: Option<usize>,
    details: Option<Action>,
    items: Vec<Item>,
    focus: usize,
}

fn unfinished(record: &WatchRecord) -> bool {
    !matches!(
        classify(Some(Progress {
            position: record.position,
            duration: record.duration,
        })),
        ResumeState::Watched
    )
}

impl App {
    /// The page of the series a watched file belongs to: the one in the library,
    /// or the show itself for an episode that was streamed.
    fn details_of(
        &mut self,
        series: Option<usize>,
        record: Option<&WatchRecord>,
    ) -> Option<Action> {
        if let Some(index) = series {
            return Some(Action::OpenSeries(index));
        }
        let key = &record?.key;
        if let Some((show, _)) = key.parse_al() {
            return Some(Action::OpenShow(show));
        }
        self.torrent_history_load();
        torrent_history::find_episode(&self.torrents.history, &key.0)
            .map(|(entry, _)| entry.show)
            .filter(|show| *show != 0)
            .map(Action::OpenShow)
    }

    fn open_card_menu(
        &mut self,
        path: PathBuf,
        title: String,
        meta: String,
        record: Option<WatchRecord>,
        series: Option<usize>,
    ) {
        let mut items = vec![Item::Play];
        let going = record.as_ref().is_some_and(unfinished);
        if going && record.as_ref().is_some_and(|r| r.position > 5.0) {
            items.push(Item::StartOver);
        }
        let details = self.details_of(series, record.as_ref());
        if details.is_some() {
            items.push(Item::Details);
        }
        if going && record.as_ref().is_some_and(|r| r.duration > 0.0) {
            items.push(Item::Watched);
        }
        if record.is_some() {
            items.push(Item::Remove);
        }
        let previews_paused = self.previews_paused();
        if let Some(thumbs) = self.live.start_thumbnails() {
            thumbs.set_paused(previews_paused);
            thumbs.open(Some(&path));
            thumbs.request(record.as_ref().map_or(0.0, |r| r.position.max(1.0)));
        }
        let menu = MenuState {
            play: Action::Play { path, series },
            title,
            meta,
            record,
            series,
            details,
            items,
            focus: 0,
        };
        self.show_card_menu(menu, Image::default());
    }

    fn show_card_menu(&mut self, menu: MenuState, frame: Image) {
        self.modals.card_menu = Some(menu);
        if let Some(ui) = self.ui() {
            ui.global::<CardMenu>().set_frame(frame);
        }
        self.sync_card_menu();
    }

    pub(super) fn card_held(&mut self, row: usize, col: usize) {
        if self.ignore_input || self.screen != Screen::Home {
            return;
        }
        let Some(cell) = self.home.cell_at(row, col) else {
            return;
        };
        if !matches!(cell, Cell::Continue { .. } | Cell::NextUp { .. }) {
            return;
        }
        self.home.nav.select(row, col);
        let card = self
            .home
            .shelf_of(row)
            .and_then(|s| s.cards.get(col))
            .cloned()
            .unwrap_or_default();
        let frame = match cell {
            Cell::NextUp { .. } => self.card_art(&card, Some(&cell), true).1,
            _ => Image::default(),
        };
        let meta = if card.on_art.is_empty() {
            card.meta
        } else {
            card.on_art
        };
        match cell {
            Cell::Continue { record, series } => {
                self.open_card_menu(record.key.to_path(), card.title, meta, Some(record), series);
            }
            Cell::NextUp { show, .. } => {
                let Some(play) = self.home.activate(row, col) else {
                    return;
                };
                let menu = MenuState {
                    play,
                    title: card.title,
                    meta,
                    record: None,
                    series: None,
                    details: Some(Action::OpenShow(show)),
                    items: vec![Item::Play, Item::Details],
                    focus: 0,
                };
                self.show_card_menu(menu, frame);
            }
            _ => {}
        }
    }

    pub(super) fn hero_more(&mut self) {
        if self.ignore_input || self.screen != Screen::Home {
            return;
        }
        let Some(hero) = self.home.hero.clone().filter(|h| h.show.is_none()) else {
            return;
        };
        let meta = if hero.record.is_some() {
            hero.play
        } else {
            hero.facts.join(", ")
        };
        self.open_card_menu(hero.path, hero.title, meta, hero.record, hero.series);
    }

    fn sync_card_menu(&self) {
        let Some(ui) = self.ui() else { return };
        let g = ui.global::<CardMenu>();
        let Some(menu) = &self.modals.card_menu else {
            g.set_open(false);
            return;
        };
        let going = menu.record.as_ref().is_some_and(unfinished);
        let items = menu_items(menu.items.iter().map(|item| {
            let (label, glyph) = match item {
                Item::Play if going => ("Resume", "play"),
                Item::Play => ("Play", "play"),
                Item::StartOver => ("Start over", "rotate-ccw"),
                Item::Details => ("Series details", "info"),
                Item::Watched => ("Mark as watched", "circle-check"),
                Item::Remove => ("Remove from history", "trash-2"),
            };
            (label, glyph, *item == Item::Remove)
        }));
        let (c1, c2) = art::colors(&menu.title);
        g.set_title(menu.title.as_str().into());
        g.set_meta(menu.meta.as_str().into());
        g.set_progress(
            menu.record
                .as_ref()
                .filter(|r| r.duration > 0.0)
                .map_or(-1.0, |r| (r.position / r.duration).clamp(0.0, 1.0) as f32),
        );
        g.set_c1(art::color(c1));
        g.set_c2(art::color(c2));
        g.set_initials(art::initials(&menu.title).into());
        g.set_items(items);
        g.set_focused(menu.focus as i32);
        g.set_open(true);
    }

    pub(super) fn close_card_menu(&mut self) {
        if self.modals.card_menu.take().is_none() {
            return;
        }
        if self.screen != Screen::Player
            && let Some(thumbs) = self.live.thumbnails()
        {
            thumbs.open(None);
        }
        if let Some(ui) = self.ui() {
            let g = ui.global::<CardMenu>();
            g.set_open(false);
            g.set_frame(Image::default());
        }
    }

    pub(super) fn card_menu_frame(&mut self, image: &Image) -> bool {
        if self.modals.card_menu.is_none() || self.screen == Screen::Player {
            return false;
        }
        if let Some(ui) = self.ui() {
            ui.global::<CardMenu>().set_frame(image.clone());
        }
        true
    }

    fn card_menu_pick(&mut self, index: usize) {
        let Some(menu) = &self.modals.card_menu else {
            return;
        };
        let Some(item) = menu.items.get(index).copied() else {
            return;
        };
        let (play, series, record) = (menu.play.clone(), menu.series, menu.record.clone());
        let details = menu.details.clone();
        self.close_card_menu();
        let now = miop_util::time::unix_now();
        let action = match item {
            Item::Play => Some(play),
            Item::StartOver => {
                if let Some(r) = record {
                    let fresh = WatchRecord {
                        position: 0.0,
                        updated_at: now,
                        ..r
                    };
                    if let Err(e) = self.store.save_watch(&fresh) {
                        eprintln!("miop: cannot save progress: {e:#}");
                    }
                }
                Some(play)
            }
            Item::Details => details,
            Item::Watched | Item::Remove => {
                if let Some(r) = record {
                    let result = if item == Item::Watched {
                        self.store.save_watch(&WatchRecord {
                            position: r.duration,
                            updated_at: now,
                            ..r.clone()
                        })
                    } else {
                        self.store.forget_watch(&r.key)
                    };
                    if let Err(e) = result {
                        eprintln!("miop: cannot change the history: {e:#}");
                    }
                    if item == Item::Watched
                        && let Some((show, episode)) = self.key_for_write(&r.key, series)
                    {
                        self.mark_watched_on_list(show, episode);
                    }
                }
                self.rebuild_home();
                self.rebuild_library();
                self.show_screen();
                None
            }
        };
        self.after_action(action);
    }

    pub(super) fn input_card_menu(&mut self, input: Input) -> bool {
        let Some(menu) = &mut self.modals.card_menu else {
            return false;
        };
        match menu_key(&mut menu.focus, menu.items.len(), false, input) {
            MenuKey::Pick(index) => self.card_menu_pick(index),
            MenuKey::Close => self.close_card_menu(),
            MenuKey::Moved => self.sync_card_menu(),
        }
        true
    }
}

pub(super) fn wire(ui: &crate::AppWindow) {
    let g = ui.global::<CardMenu>();
    g.on_picked(|i| {
        with_app(move |a| a.card_menu_pick(i as usize));
    });
    g.on_close(|| {
        with_app(App::close_card_menu);
    });
    let b = ui.global::<Browse>();
    b.on_card_held(|r, c| {
        with_app(move |a| a.card_held(r as usize, c as usize));
    });
    b.on_hero_more(|| {
        with_app(App::hero_more);
    });
    b.on_hero_slide(|i| {
        with_app(move |a| a.hero_slide(i as usize));
    });
}
