pub const SIDE: usize = 4;
pub const CAPACITY: usize = SIDE * SIDE;
pub const LEFT: i32 = 0;
pub const RIGHT: i32 = 1;
pub const UP: i32 = 2;
pub const DOWN: i32 = 3;

#[derive(Clone, PartialEq)]
pub struct Layout {
    pub cells: [i32; CAPACITY],
}
impl Default for Layout {
    fn default() -> Self {
        let mut cells = [0; CAPACITY];
        cells[0] = 1;
        cells[1] = 2;
        Self { cells }
    }
}
impl Layout {
    pub fn add(&mut self) -> Option<i32> {
        let id = (1..=CAPACITY as i32).find(|n| !self.cells.contains(n))?;
        let index = self.cells.iter().position(|&n| n == 0)?;
        self.cells[index] = id;
        Some(id)
    }
    pub fn place(&mut self, id: i32, index: usize) {
        if index < CAPACITY
            && let Some(old) = self.cells.iter().position(|&n| n == id)
        {
            self.cells.swap(old, index);
        }
    }
    pub fn neighbor(&self, id: i32, dir: i32, online: impl Fn(i32) -> bool) -> Option<i32> {
        let index = self.cells.iter().position(|&n| n == id)?;
        let (dx, dy) = match dir {
            LEFT => (-1, 0),
            RIGHT => (1, 0),
            UP => (0, -1),
            DOWN => (0, 1),
            _ => return None,
        };
        let (mut x, mut y) = ((index % SIDE) as i32, (index / SIDE) as i32);
        loop {
            x += dx;
            y += dy;
            if !(0..SIDE as i32).contains(&x) || !(0..SIDE as i32).contains(&y) {
                return None;
            }
            let next = self.cells[y as usize * SIDE + x as usize];
            if next > 0 && online(next) {
                return Some(next);
            }
        }
    }
}
pub type Shared = std::sync::Arc<std::sync::Mutex<Layout>>;
