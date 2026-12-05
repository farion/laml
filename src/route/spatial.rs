//! Call-local broad-phase grid for obstacle and connector segment queries.
use std::collections::BTreeMap;

const CELL: f64 = 128.0;
#[derive(Default)]
pub(super) struct Index {
    cells: BTreeMap<(i32, i32), Vec<usize>>,
    global: Vec<usize>,
    len: usize,
}
impl Index {
    pub fn new(rects: impl Iterator<Item = (f64, f64, f64, f64)>) -> Self {
        let mut index = Self::default();
        for (i, (l, t, r, b)) in rects.enumerate() {
            index.len += 1;
            if count(l, t, r, b) > 4096 {
                index.global.push(i);
                continue;
            }
            for x in cell(l)..=cell(r) {
                for y in cell(t)..=cell(b) {
                    index.cells.entry((x, y)).or_default().push(i);
                }
            }
        }
        index
    }
    pub fn query(&self, l: f64, t: f64, r: f64, b: f64) -> impl Iterator<Item = usize> + '_ {
        let large = count(l, t, r, b) > 4096;
        (0..if large { self.len } else { 0 })
            .chain(self.global.iter().copied().filter(move |_| !large))
            .chain(
                (cell(l)..=cell(r))
                    .take(if large { 0 } else { usize::MAX })
                    .flat_map(move |x| {
                        (cell(t)..=cell(b)).flat_map(move |y| {
                            self.cells.get(&(x, y)).into_iter().flatten().copied()
                        })
                    }),
            )
    }
}
fn cell(v: f64) -> i32 {
    (v / CELL).floor() as i32
}
fn count(l: f64, t: f64, r: f64, b: f64) -> u64 {
    let width = (i64::from(cell(r)) - i64::from(cell(l)) + 1).max(0) as u64;
    let height = (i64::from(cell(b)) - i64::from(cell(t)) + 1).max(0) as u64;
    width.saturating_mul(height)
}
