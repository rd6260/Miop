use miop_core::media::MediaKey;
use miop_core::resume::{Progress, ResumeState, classify, watched_duration};
use miop_store::WatchRecord;

use super::App;
use crate::overlays::{Kind, Modal, Toast};
use crate::screen::{Action, Screen};
use crate::series::{Focus, PER_PAGE, Row};

pub(super) const PLAY: &str = "Play";
pub(super) const REPLAY: &str = "Replay";
pub(super) const WATCHED: &str = "Mark as watched";
pub(super) const UNWATCHED: &str = "Mark as unwatched";
pub(super) const FIND: &str = "Find torrent";
pub(super) const CHANGE: &str = "Change torrent";

pub(super) struct Target {
    play: Option<Action>,
    key: MediaKey,
    title: String,
    /// The AniList show and episode, when it is known which one this is.
    place: Option<(i64, u32)>,
}

fn choices(play: bool, watched: bool, place: bool, picked: bool) -> Vec<&'static str> {
    let mut items = Vec::new();
    if play {
        items.push(if watched { REPLAY } else { PLAY });
    }
    items.push(if watched { UNWATCHED } else { WATCHED });
    if place {
        items.push(if picked { CHANGE } else { FIND });
    }
    items
}

impl App {
    fn episode_target(&self, row: usize) -> Option<(Target, Vec<&'static str>)> {
        let controls = self.series_controls()?;
        let index = controls.range() * PER_PAGE + row;
        if controls.tab != 0 || index >= controls.page().1 {
            return None;
        }
        if let Some(show) = self.preview_id() {
            return Some(self.show_episode_target(show, index as u32 + 1));
        }
        let state = self.series.as_ref()?;
        let series = self.library.series.get(state.index)?;
        let watched = matches!(state.states.get(index), Some(ResumeState::Watched));
        let play = state.activate(row, series);
        match *state.rows.get(index)? {
            Row::Remote { show, episode } => {
                let picked = self.torrent_episode_known(show, episode);
                Some((
                    Target {
                        play,
                        key: MediaKey::al(show, episode),
                        title: self.show_title(show),
                        place: Some((show, episode)),
                    },
                    choices(true, watched, true, picked),
                ))
            }
            Row::Local(at) => {
                let episode = &series.episodes[at];
                let key = episode.file.key();
                let place = self.key_on_list(&key, Some(state.index)).or_else(|| {
                    let season = episode.parsed.season.unwrap_or(1).max(1);
                    let number = episode.parsed.episode.as_ref()?.number;
                    let remote = state.remote.iter().find(|r| r.season == season)?;
                    Some((remote.show, number))
                });
                Some((
                    Target {
                        play,
                        key,
                        title: crate::fmt::display_title(&episode.file.path),
                        place,
                    },
                    choices(true, watched, place.is_some(), false),
                ))
            }
        }
    }

    fn show_episode_target(&self, show: i64, episode: u32) -> (Target, Vec<&'static str>) {
        let picked = self.torrent_episode_known(show, episode);
        let play = (picked || self.has_sources()).then_some(Action::Find {
            show,
            episode,
            auto: true,
        });
        let items = choices(
            play.is_some(),
            self.episode_watched(show, episode),
            true,
            picked,
        );
        let target = Target {
            play,
            key: MediaKey::al(show, episode),
            title: self.show_title(show),
            place: Some((show, episode)),
        };
        (target, items)
    }

    fn show_title(&self, show: i64) -> String {
        self.meta
            .data
            .by_id(show)
            .map_or_else(String::new, |s| s.title().to_owned())
    }

    pub(super) fn episode_has_options(&self) -> bool {
        self.series_controls()
            .is_some_and(|c| c.focus == Focus::Episodes && c.tab == 0 && !c.episodes.is_empty())
    }

    pub(crate) fn series_episode_menu(&mut self, row: usize) {
        if self.ignore_input
            || !matches!(self.screen, Screen::Series | Screen::Preview)
            || self.modals.library_menu.is_some()
        {
            return;
        }
        self.torrent_history_load();
        let Some((target, items)) = self.episode_target(row) else {
            return;
        };
        if let Some(controls) = self.series_controls_mut() {
            let index = controls.range() * PER_PAGE + row;
            controls.focus = Focus::Episodes;
            controls.episodes.select(index);
        }
        self.sync_series_focus();
        self.open_episode_menu(row, target, items);
    }

    pub(super) fn episode_menu_picked(&mut self, target: Target, choice: &str) {
        match choice {
            PLAY | REPLAY => self.after_action(target.play),
            WATCHED => self.watch_episode(&target),
            UNWATCHED => self.ask_unwatch_episode(target),
            FIND | CHANGE => {
                if let Some((show, episode)) = target.place {
                    self.open_find(show, episode, false);
                }
            }
            _ => {}
        }
    }

    fn save_watched(&self, key: MediaKey, title: String, at: i64) {
        let known = self.store.watch(&key).ok().flatten();
        let duration = watched_duration(known.map_or(0.0, |r| r.duration));
        let record = WatchRecord {
            key,
            title,
            position: duration,
            duration,
            updated_at: at,
        };
        self.persisted("progress", self.store.save_watch(&record));
    }

    fn saved_as_watched(&self, key: &MediaKey) -> bool {
        let progress = self.store.watch(key).ok().flatten().map(|r| Progress {
            position: r.position,
            duration: r.duration,
        });
        classify(progress) == ResumeState::Watched
    }

    fn watch_episode(&mut self, target: &Target) {
        self.save_watched(
            target.key.clone(),
            target.title.clone(),
            miop_util::time::unix_now(),
        );
        self.episode_marks_changed(|app| {
            if let Some((show, episode)) = target.place {
                app.mark_watched_on_list(show, episode);
            }
        });
    }

    /// Taking an episode back also takes the ones after it off an account, which only
    /// counts how far it got, so that is asked about first.
    fn ask_unwatch_episode(&mut self, target: Target) {
        let Some((show, episode)) = target.place else {
            self.unwatch_episode(&target.key, None);
            return;
        };
        if !self.list_loses_more_than(show, episode) {
            self.unwatch_episode(&target.key, target.place);
            return;
        }
        let back = match episode {
            1 => "the start".to_string(),
            n => format!("episode {}", n - 1),
        };
        let later = self
            .list_reach(show)
            .is_some_and(|(reached, _)| reached > episode);
        let body = if later {
            format!(
                "Your list only keeps how far you are, so it goes back to {back} there. \
                 Miop still shows the later episodes as watched."
            )
        } else {
            format!("Your list has the show as completed. It goes back to watching, at {back}.")
        };
        self.overlays.push_modal(
            Modal::new(
                Kind::Info,
                "circle",
                format!("Mark episode {episode} as unwatched?"),
                "Mark as unwatched",
                Some(Action::UnwatchEpisode {
                    key: target.key,
                    show,
                    episode,
                }),
            )
            .body(body)
            .secondary("Cancel", None)
            .key("unwatch-episode"),
        );
        self.sync_overlays();
    }

    pub(super) fn unwatch_episode(&mut self, key: &MediaKey, place: Option<(i64, u32)>) {
        let on_list = place.is_some_and(|(show, episode)| self.list_watched(show, episode));
        if let Some((show, episode)) = place
            && !self.prefs.private_mode
            && let Some((last, at)) = self.list_reach(show)
        {
            self.keep_later_episodes(show, episode, last, at);
        }
        self.persisted("progress", self.store.forget_watch(key));
        if let Some((show, episode)) = place {
            let streamed = MediaKey::al(show, episode);
            if streamed != *key {
                self.persisted("progress", self.store.forget_watch(&streamed));
            }
        }
        self.episode_marks_changed(|app| {
            if let Some((show, episode)) = place {
                app.unmark_on_list(show, episode);
            }
        });
        if on_list && self.prefs.private_mode {
            self.push_toast(
                Toast::new(Kind::Info, "eye-off", "Still watched on your list")
                    .body("Private mode is on, so your list stays as it is"),
            );
        }
    }

    /// Saves in Miop the episodes after `episode` that only the list says were watched,
    /// with the time the list last changed, so they do not move to the front of the history.
    fn keep_later_episodes(&self, show: i64, episode: u32, last: u32, at: i64) {
        let mut keep: Vec<(MediaKey, String)> = Vec::new();
        if let Some(index) = self
            .series
            .as_ref()
            .filter(|_| self.screen == Screen::Series)
            .map(|s| s.index)
            && let Some(series) = self.library.series.get(index)
        {
            for file in series.episodes.iter().map(|e| &e.file) {
                let key = file.key();
                if self
                    .key_on_list(&key, Some(index))
                    .is_some_and(|(id, n)| id == show && n > episode && n <= last)
                {
                    keep.push((key, crate::fmt::display_title(&file.path)));
                }
            }
        }
        let title = self.show_title(show);
        keep.extend((episode + 1..=last).map(|n| (MediaKey::al(show, n), title.clone())));
        for (key, title) in keep {
            if !self.saved_as_watched(&key) {
                self.save_watched(key, title, at);
            }
        }
    }

    /// Shows a changed episode everywhere without moving the selection off it.
    fn episode_marks_changed(&mut self, list: impl FnOnce(&mut Self)) {
        let at = self.series_controls().map(|c| c.episodes.index());
        self.refresh_after_playback();
        self.rebuild_library();
        list(self);
        if let (Some(at), Some(controls)) = (at, self.series_controls_mut()) {
            controls.episodes.select(at);
        }
        self.sync_series();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_follows_the_episode() {
        assert_eq!(choices(true, false, true, false), [PLAY, WATCHED, FIND]);
        assert_eq!(choices(true, true, true, true), [REPLAY, UNWATCHED, CHANGE]);
        assert_eq!(choices(true, false, false, false), [PLAY, WATCHED]);
        assert_eq!(choices(false, true, true, false), [UNWATCHED, FIND]);
    }
}
