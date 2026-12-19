use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use miop_core::library::build_library;
use miop_core::media::FileEntry;
use miop_sources::drives::Place;
use miop_sources::local;

use crate::fmt::count;

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    pub videos: usize,
    pub shows: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub name: String,
    pub path: PathBuf,
    pub detail: String,
    pub locked: bool,
    pub videos: usize,
    pub folders: Vec<Folder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeRow {
    Drive(usize),
    Folder(usize, usize),
}

pub fn scan(place: Place, depth: usize) -> Drive {
    let files = if place.locked {
        Vec::new()
    } else {
        local::scan_videos(&place.path, depth)
    };
    let videos = files.len();
    Drive {
        folders: group_folders(&place.path, files),
        name: place.name,
        path: place.path,
        detail: place.detail,
        locked: place.locked,
        videos,
    }
}

pub fn group_folders(root: &Path, files: Vec<FileEntry>) -> Vec<Folder> {
    let mut groups: BTreeMap<String, Vec<FileEntry>> = BTreeMap::new();
    for file in files {
        let Ok(rest) = file.path.strip_prefix(root) else {
            continue;
        };
        let mut parts = rest.components();
        let (Some(top), Some(_)) = (parts.next(), parts.next()) else {
            continue;
        };
        let name = top.as_os_str().to_string_lossy().into_owned();
        groups.entry(name).or_default().push(file);
    }
    groups
        .into_iter()
        .map(|(name, files)| Folder {
            path: root.join(&name),
            videos: files.len(),
            shows: build_library(files).series.len(),
            name,
        })
        .collect()
}

pub fn tree(drives: &[Drive]) -> Vec<TreeRow> {
    drives
        .iter()
        .enumerate()
        .flat_map(|(d, drive)| {
            std::iter::once(TreeRow::Drive(d))
                .chain((0..drive.folders.len()).map(move |f| TreeRow::Folder(d, f)))
        })
        .collect()
}

fn roots(drives: &[Drive]) -> BTreeSet<PathBuf> {
    drives
        .iter()
        .filter(|d| !d.locked)
        .map(|d| d.path.clone())
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pick {
    pub everything: bool,
    pub chosen: BTreeSet<PathBuf>,
}

/// A drive or folder the user can add to the chosen list.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub path: PathBuf,
    pub label: String,
}

impl Pick {
    /// Starts from the saved folders: nothing on a new machine, everything only when every drive is a folder.
    pub fn new(folders: Vec<PathBuf>, drives: &[Drive]) -> Self {
        let chosen: BTreeSet<PathBuf> = folders.into_iter().collect();
        Self {
            everything: !chosen.is_empty() && chosen == roots(drives),
            chosen,
        }
    }

    /// Adds a drive or folder. A whole drive takes the place of its folders already in the list.
    pub fn add(&mut self, path: PathBuf, drives: &[Drive]) {
        if let Some(drive) = drives.iter().find(|d| d.path == path) {
            for folder in &drive.folders {
                self.chosen.remove(&folder.path);
            }
        }
        self.chosen.insert(path);
    }

    pub fn remove(&mut self, path: &Path) {
        self.chosen.remove(path);
    }

    /// What "Add folder" offers: each unlocked drive and its folders, minus what the list already covers.
    pub fn candidates(&self, drives: &[Drive]) -> Vec<Candidate> {
        let mut out = Vec::new();
        for drive in drives.iter().filter(|d| !d.locked) {
            if self.chosen.contains(&drive.path) {
                continue;
            }
            out.push(Candidate {
                path: drive.path.clone(),
                label: format!(
                    "{} (whole drive, {})",
                    drive.name,
                    count(drive.videos, "video")
                ),
            });
            out.extend(
                drive
                    .folders
                    .iter()
                    .filter(|f| !self.chosen.contains(&f.path))
                    .map(|f| Candidate {
                        path: f.path.clone(),
                        label: format!(
                            "{} on {}, {}",
                            f.name,
                            drive.name,
                            count(f.videos, "video")
                        ),
                    }),
            );
        }
        out
    }

    /// The drive or folder a chosen path is, with its drive, for showing it in the list.
    pub fn describe<'a>(
        path: &Path,
        drives: &'a [Drive],
    ) -> Option<(&'a Drive, Option<&'a Folder>)> {
        drives.iter().find_map(|d| {
            if d.path == path {
                Some((d, None))
            } else {
                d.folders
                    .iter()
                    .find(|f| f.path == path)
                    .map(|f| (d, Some(f)))
            }
        })
    }

    pub fn folders(&self, drives: &[Drive]) -> Vec<PathBuf> {
        if self.everything {
            roots(drives).into_iter().collect()
        } else {
            self.chosen.iter().cloned().collect()
        }
    }

    pub fn videos(&self, drives: &[Drive]) -> usize {
        drives
            .iter()
            .map(|d| {
                if self.everything || self.chosen.contains(&d.path) {
                    d.videos
                } else {
                    d.folders
                        .iter()
                        .filter(|f| self.chosen.contains(&f.path))
                        .map(|f| f.videos)
                        .sum()
                }
            })
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> FileEntry {
        FileEntry {
            path: PathBuf::from(path),
            size: 1,
            modified: 0,
        }
    }

    fn drive(path: &str, folders: &[(&str, usize)], locked: bool) -> Drive {
        Drive {
            name: path.into(),
            path: PathBuf::from(path),
            detail: String::new(),
            locked,
            videos: folders.iter().map(|(_, n)| n).sum(),
            folders: folders
                .iter()
                .map(|(name, videos)| Folder {
                    name: (*name).into(),
                    path: Path::new(path).join(name),
                    videos: *videos,
                    shows: 1,
                })
                .collect(),
        }
    }

    #[test]
    fn videos_are_grouped_by_their_top_folder_with_show_counts() {
        let files = vec![
            file("/d/Anime/Frieren/Frieren - 01.mkv"),
            file("/d/Anime/Frieren/Frieren - 02.mkv"),
            file("/d/Anime/Bocchi - 01.mkv"),
            file("/d/Movies/Your Name.mkv"),
            file("/d/loose.mkv"),
        ];
        let folders = group_folders(Path::new("/d"), files);
        let summary: Vec<_> = folders
            .iter()
            .map(|f| (f.name.as_str(), f.videos, f.shows))
            .collect();
        assert_eq!(summary, [("Anime", 3, 2), ("Movies", 1, 1)]);
        assert_eq!(folders[0].path, PathBuf::from("/d/Anime"));
    }

    #[test]
    fn a_new_machine_starts_with_nothing_and_everything_only_when_every_drive_is_a_folder() {
        let drives = vec![drive("/a", &[("x", 2)], false), drive("/c", &[], true)];
        let fresh = Pick::new(Vec::new(), &drives);
        assert!(!fresh.everything);
        assert!(fresh.folders(&drives).is_empty());
        assert!(Pick::new(vec![PathBuf::from("/a")], &drives).everything);
        assert!(!Pick::new(vec![PathBuf::from("/a/x")], &drives).everything);
        assert!(!Pick::new(Vec::new(), &[]).everything);
    }

    #[test]
    fn a_whole_drive_takes_the_place_of_its_folders() {
        let drives = vec![drive("/a", &[("x", 2), ("y", 3)], false)];
        let mut pick = Pick::default();
        pick.add(PathBuf::from("/a/x"), &drives);
        assert_eq!(pick.videos(&drives), 2);
        pick.add(PathBuf::from("/a"), &drives);
        assert_eq!(pick.chosen, BTreeSet::from([PathBuf::from("/a")]));
        assert_eq!(pick.videos(&drives), 5);
        pick.remove(Path::new("/a"));
        assert!(pick.chosen.is_empty());
    }

    #[test]
    fn add_folder_offers_what_the_list_does_not_cover_yet() {
        let drives = vec![
            drive("/a", &[("x", 2), ("y", 3)], false),
            drive("/c", &[], true),
        ];
        let mut pick = Pick::default();
        let paths = |pick: &Pick| -> Vec<PathBuf> {
            pick.candidates(&drives)
                .into_iter()
                .map(|c| c.path)
                .collect()
        };
        assert_eq!(
            paths(&pick),
            [
                PathBuf::from("/a"),
                PathBuf::from("/a/x"),
                PathBuf::from("/a/y")
            ]
        );
        pick.add(PathBuf::from("/a/x"), &drives);
        assert_eq!(paths(&pick), [PathBuf::from("/a"), PathBuf::from("/a/y")]);
        pick.add(PathBuf::from("/a"), &drives);
        assert!(paths(&pick).is_empty());
        assert_eq!(pick.candidates(&drives).len(), 0);
        let fresh = Pick::default().candidates(&drives);
        assert_eq!(fresh[0].label, "/a (whole drive, 5 videos)");
        assert_eq!(fresh[1].label, "x on /a, 2 videos");
    }

    #[test]
    fn a_chosen_path_is_found_as_a_drive_or_one_of_its_folders() {
        let drives = vec![drive("/a", &[("x", 2)], false)];
        assert!(matches!(
            Pick::describe(Path::new("/a"), &drives),
            Some((_, None))
        ));
        assert!(matches!(
            Pick::describe(Path::new("/a/x"), &drives),
            Some((_, Some(f))) if f.name == "x"
        ));
        assert!(Pick::describe(Path::new("/gone"), &drives).is_none());
    }

    #[test]
    fn a_locked_drive_is_not_offered() {
        let drives = vec![drive("/c", &[], true)];
        assert!(Pick::default().candidates(&drives).is_empty());
        assert_eq!(tree(&drives), [TreeRow::Drive(0)]);
    }
}
