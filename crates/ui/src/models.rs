use slint::{Model, ModelRc, VecModel};

use crate::{CardData, ShelfData};

fn update<T: Clone + PartialEq + 'static>(model: &ModelRc<T>, items: &[T]) -> Option<()> {
    let vec = model.as_any().downcast_ref::<VecModel<T>>()?;
    let old = vec.row_count();
    for (i, item) in items.iter().enumerate() {
        if i < old {
            if vec.row_data(i).as_ref() != Some(item) {
                vec.set_row_data(i, item.clone());
            }
        } else {
            vec.push(item.clone());
        }
    }
    for i in (items.len()..old).rev() {
        vec.remove(i);
    }
    Some(())
}

pub fn reuse<T: Clone + PartialEq + 'static>(current: &ModelRc<T>, items: Vec<T>) -> ModelRc<T> {
    if update(current, &items).is_some() {
        current.clone()
    } else {
        ModelRc::new(VecModel::from(items))
    }
}

pub fn sync<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    items: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) {
    if update(&current, &items).is_none() {
        set(ModelRc::new(VecModel::from(items)));
    }
}

pub fn sync_shelves(
    current: ModelRc<ShelfData>,
    shelves: impl IntoIterator<Item = (ShelfData, Vec<CardData>)>,
    set: impl FnOnce(ModelRc<ShelfData>),
) {
    let shelves = shelves
        .into_iter()
        .enumerate()
        .map(|(i, (mut shelf, cards))| {
            let old = current
                .row_data(i)
                .filter(|old| old.title == shelf.title && old.wide == shelf.wide)
                .map_or_else(ModelRc::default, |old| old.cards);
            shelf.cards = reuse(&old, cards);
            shelf
        })
        .collect();
    sync(current, shelves, set);
}

const SHELVES: usize = 32;

/// A sideways scroll position for each shelf of a page.
pub fn shelf_scrolls() -> ModelRc<f32> {
    ModelRc::new(VecModel::from(vec![0.0; SHELVES]))
}

/// Moves the scroll positions with their shelves when those change places.
pub fn follow_shelves(old: &ModelRc<ShelfData>, xs: &ModelRc<f32>, titles: &[&str]) {
    let before: Vec<(String, f32)> = old
        .iter()
        .zip(xs.iter())
        .map(|(shelf, x)| (shelf.title.to_string(), x))
        .collect();
    for i in 0..xs.row_count() {
        let x = titles
            .get(i)
            .and_then(|title| before.iter().find(|(old, _)| old == title))
            .map_or(0.0, |(_, x)| *x);
        xs.set_row_data(i, x);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_positions_move_with_their_shelves() {
        let shelf = |title: &str| ShelfData {
            title: title.into(),
            ..ShelfData::default()
        };
        let old = ModelRc::new(VecModel::from(vec![shelf("Trending"), shelf("Popular")]));
        let xs = shelf_scrolls();
        xs.set_row_data(0, -40.0);
        xs.set_row_data(1, -90.0);
        follow_shelves(&old, &xs, &["Continue watching", "Trending", "Popular"]);
        let now: Vec<f32> = xs.iter().take(4).collect();
        assert_eq!(now, [0.0, -40.0, -90.0, 0.0]);
    }
}
