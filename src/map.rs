//! The map that everyone in the lounge walks on (MAP-1). It ships with the
//! program, and nobody can edit it (MAP-11).
//!
//! The web app draws the same map from the same file, `web/src/map.json`, and has
//! the same rules for steps in `web/src/map.ts`. So change both together, or the
//! service puts people back who have done nothing wrong.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// How long a step to the next tile takes, which makes 5 tiles a second.
pub const STEP_TIME: Duration = Duration::from_millis(200);

/// The same for a diagonal step, which is longer by the square root of 2.
pub const DIAGONAL_STEP_TIME: Duration = Duration::from_millis(282);

/// A place on the map, counted from the top left. An app can send any numbers, so
/// this can be outside of the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AreaKind {
    /// Everything outside of the areas in the file, with the doorways.
    #[serde(skip)]
    LoungeFloor,
    MeetingRoom,
    TrainingRoom,
}

/// The inside of a room, without its walls.
#[derive(Debug, Deserialize)]
struct Area {
    kind: AreaKind,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Area {
    fn contains(&self, tile: Tile) -> bool {
        (self.x..self.x + self.width).contains(&tile.x)
            && (self.y..self.y + self.height).contains(&tile.y)
    }
}

#[derive(Debug, Deserialize)]
pub struct Map {
    /// One character for each tile. `.` is floor, and `E` is the entrance, which is
    /// floor too. Everything else is a wall or furniture and blocks the way
    /// (MAP-3). `web/src/furniture.ts` says what each character looks like.
    rows: Vec<String>,
    areas: Vec<Area>,
}

impl Map {
    /// The map of this release.
    pub fn shipped() -> Self {
        Self::parse(include_str!("../web/src/map.json"))
    }

    /// Reads a map that is part of the program, and so has to be right.
    fn parse(json: &str) -> Self {
        serde_json::from_str(json).expect("the map can be read")
    }

    fn character(&self, tile: Tile) -> Option<u8> {
        let row = self.rows.get(usize::try_from(tile.y).ok()?)?;
        row.as_bytes().get(usize::try_from(tile.x).ok()?).copied()
    }

    /// Whether an avatar can stand on a tile. Other avatars never matter, so
    /// nobody can hold a doorway (MAP-3).
    fn is_free(&self, tile: Tile) -> bool {
        matches!(self.character(tile), Some(b'.' | b'E'))
    }

    pub fn area(&self, tile: Tile) -> AreaKind {
        let area = self.areas.iter().find(|area| area.contains(tile));
        area.map_or(AreaKind::LoungeFloor, |area| area.kind)
    }

    /// How long it takes to walk from a free tile to one next to it. There is no
    /// answer if the way is blocked, or if the tiles are not next to each other.
    pub fn step_time(&self, from: Tile, to: Tile) -> Option<Duration> {
        // First, because the numbers can be too big to calculate with otherwise.
        if !self.is_free(to) {
            return None;
        }
        match ((to.x - from.x).abs(), (to.y - from.y).abs()) {
            (1, 0) | (0, 1) => Some(STEP_TIME),
            // Nobody squeezes through between two corners, or cuts one.
            (1, 1) => {
                let sides = [Tile { x: to.x, ..from }, Tile { y: to.y, ..from }];
                let is_open = sides.into_iter().all(|side| self.is_free(side));
                is_open.then_some(DIAGONAL_STEP_TIME)
            }
            _ => None,
        }
    }

    /// Where the visits of a user start (MAP-4). The entrance has more than one
    /// tile, so that arrivals do not all stand on the same one.
    pub fn entrance(&self, user_id: u64) -> Tile {
        let entrance = self.entrance_tiles();
        let index = user_id % entrance.len() as u64;
        entrance[index as usize]
    }

    fn entrance_tiles(&self) -> Vec<Tile> {
        let tiles = self.tiles();
        let entrance = tiles.filter(|&tile| self.character(tile) == Some(b'E'));
        entrance.collect()
    }

    fn tiles(&self) -> impl Iterator<Item = Tile> {
        self.rows.iter().zip(0..).flat_map(|(row, y)| {
            let columns = 0..row.len() as i32;
            columns.map(move |x| Tile { x, y })
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    /// A room on the right with a doorway at (3, 1), a table at (1, 2) and the
    /// entrance at (1, 1).
    pub fn small() -> Map {
        let map = json!({
            "rows": [
                "#######",
                "#E....#",
                "#T.#..#",
                "#..#..#",
                "#######",
            ],
            "areas": [
                { "kind": "meeting_room", "x": 4, "y": 1, "width": 2, "height": 3 },
            ],
        });
        Map::parse(&map.to_string())
    }

    fn tile(x: i32, y: i32) -> Tile {
        Tile { x, y }
    }

    /// Every tile that can be reached from another one.
    fn reachable(map: &Map, start: Tile) -> Vec<Tile> {
        let mut reached = vec![start];
        let mut next = 0;
        while let Some(&from) = reached.get(next) {
            next += 1;
            for (x, y) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let to = tile(from.x + x, from.y + y);
                if map.step_time(from, to).is_some() && !reached.contains(&to) {
                    reached.push(to);
                }
            }
        }
        reached
    }

    #[test]
    fn the_shipped_map_has_every_area() {
        let map = Map::shipped();
        let count = |kind| map.areas.iter().filter(|area| area.kind == kind).count();
        assert!(count(AreaKind::MeetingRoom) >= 6);
        assert_eq!(count(AreaKind::TrainingRoom), 1);

        // No tile is in two areas, and no wall is in any.
        for tile in map.tiles() {
            let areas = map.areas.iter().filter(|area| area.contains(tile)).count();
            let is_wall = map.character(tile) == Some(b'#');
            assert!(areas <= usize::from(!is_wall), "{tile:?}");
        }
        for area in &map.areas {
            let is_inside = |&tile: &Tile| area.contains(tile);
            let tiles = map.tiles().filter(is_inside).count() as i32;
            assert_eq!(tiles, area.width * area.height, "{area:?}");
        }
    }

    #[test]
    fn everyone_can_walk_everywhere_on_the_shipped_map() {
        let map = Map::shipped();
        let entrance = map.entrance_tiles();
        assert!(!entrance.is_empty());
        for &tile in &entrance {
            assert_eq!(map.area(tile), AreaKind::LoungeFloor);
        }

        let free = map.tiles().filter(|&tile| map.is_free(tile)).count();
        assert_eq!(reachable(&map, entrance[0]).len(), free);
    }

    #[test]
    fn the_shipped_map_has_a_wall_around_it() {
        let map = Map::shipped();
        let (width, height) = (map.rows[0].len(), map.rows.len());
        for (y, row) in map.rows.iter().enumerate() {
            assert_eq!(row.len(), width, "row {y}");
            assert!(row.starts_with('#') && row.ends_with('#'), "row {y}");
            let is_edge = y == 0 || y == height - 1;
            assert!(!is_edge || row.bytes().all(|tile| tile == b'#'));
        }
    }

    #[test]
    fn a_step_leads_to_a_free_tile_next_to_the_last_one() {
        let map = small();
        for (from, to, expected) in [
            (tile(1, 1), tile(2, 1), Some(STEP_TIME)),
            (tile(2, 2), tile(2, 1), Some(STEP_TIME)),
            (tile(4, 1), tile(5, 2), Some(DIAGONAL_STEP_TIME)),
            // A wall and a table
            (tile(1, 1), tile(1, 0), None),
            (tile(1, 1), tile(1, 2), None),
            // Around a corner of the table, and of the wall
            (tile(1, 1), tile(2, 2), None),
            (tile(2, 2), tile(3, 1), None),
            // Too far, and through a wall
            (tile(1, 1), tile(3, 1), None),
            (tile(2, 3), tile(4, 3), None),
            (tile(1, 1), tile(1, 1), None),
            // Not on the map
            (tile(1, 1), tile(-1, 1), None),
            (tile(1, 1), tile(i32::MIN, i32::MAX), None),
        ] {
            assert_eq!(map.step_time(from, to), expected, "{from:?} to {to:?}");
        }
    }

    #[test]
    fn a_doorway_belongs_to_the_lounge_floor() {
        let map = small();
        assert_eq!(map.area(tile(3, 1)), AreaKind::LoungeFloor);
        assert_eq!(map.area(tile(4, 1)), AreaKind::MeetingRoom);
    }
}
