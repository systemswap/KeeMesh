//! Lists that the window shows.

use std::rc::Rc;

use slint::{Model, ModelRc, VecModel};

/// The rows of a list. They are replaced as a whole, but the window learns
/// only of what differs: it then keeps the position, the focus and the
/// elements of all other rows.
pub(crate) struct Rows<T>(Rc<VecModel<T>>);

impl<T: Clone + PartialEq + 'static> Rows<T> {
    pub(crate) fn new() -> Self {
        Self(Rc::new(VecModel::default()))
    }

    /// The model for the window.
    pub(crate) fn model(&self) -> ModelRc<T> {
        ModelRc::from(Rc::clone(&self.0))
    }

    /// Replaces the rows.
    ///
    /// A list usually changes at one place: a row changes, some appear or some
    /// disappear. What is the same at the beginning and at the end therefore
    /// stays untouched.
    pub(crate) fn set(&self, rows: Vec<T>) {
        let is_same = |row: usize, new: &T| self.0.row_data(row).is_some_and(|old| old == *new);
        let (before, after) = (self.0.row_count(), rows.len());
        let shorter = before.min(after);
        let start = (0..shorter)
            .take_while(|&row| is_same(row, &rows[row]))
            .count();
        let end = (0..shorter - start)
            .take_while(|back| is_same(before - 1 - back, &rows[after - 1 - back]))
            .count();
        let (old_middle, new_middle) = (before - end - start, after - end - start);
        let moves = old_middle != new_middle;
        if moves && (old_middle > MANY || new_middle > MANY) {
            self.0.set_vec(rows);
            return;
        }
        let mut middle = rows.into_iter().skip(start).take(new_middle);
        for (row, new) in (start..).zip(middle.by_ref().take(old_middle)) {
            if !is_same(row, &new) {
                self.0.set_row_data(row, new);
            }
        }
        for (row, new) in (start + old_middle..).zip(middle) {
            self.0.insert(row, new);
        }
        for _ in new_middle..old_middle {
            self.0.remove(start + new_middle);
        }
    }
}

/// From this number of different rows on, all of them are replaced at once if
/// their number changes as well: every single insertion moves all rows behind
/// it. If only the content changes, for example because pictures have been
/// decoded, each row costs little and keeps its element.
const MANY: usize = 200;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_become_the_new_ones() {
        let rows = Rows::new();
        let states: [&[i32]; 9] = [
            &[1, 2, 3],
            &[1, 2, 3, 4],
            &[1, 9, 3, 4],
            &[1, 3, 4],
            &[1, 5, 6, 7, 3, 4],
            &[1, 1, 1],
            &[1, 1],
            &[],
            &[2, 2, 8],
        ];
        for state in states {
            rows.set(state.to_vec());
            assert_eq!(rows.0.iter().collect::<Vec<_>>(), state);
        }
        let many: Vec<i32> = (0..1000).collect();
        rows.set(many.clone());
        assert_eq!(rows.0.iter().collect::<Vec<_>>(), many);
        let others: Vec<i32> = many.iter().map(|number| number * number).collect();
        rows.set(others.clone());
        assert_eq!(rows.0.iter().collect::<Vec<_>>(), others);
    }
}
