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

/// Which way someone looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    Up,
    Down,
    Left,
    Right,
}

impl Facing {
    /// Whether a tile is in front of someone who looks this way. That is a quarter of
    /// everything around them, with both diagonals. It begins with their own tile, because
    /// avatars can stand on the same one.
    pub fn is_toward(self, from: Tile, to: Tile) -> bool {
        let (x, y) = (to.x - from.x, to.y - from.y);
        let (ahead, aside) = match self {
            Self::Up => (-y, x),
            Self::Down => (y, x),
            Self::Left => (-x, y),
            Self::Right => (x, y),
        };
        ahead >= aside.abs()
    }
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
    /// Unique, so the messages between the service and the apps use it too.
    name: String,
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
    /// (MAP-3), but [`Map::seat`] says where people can sit, and [`Map::dummies`] where the
    /// dummies are.
    /// `web/src/furniture.ts` says what each character looks like.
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

    /// Which way people look who sit on a tile, if it is a chair or a part of a
    /// sofa (MAP-7). Whoever is on such a tile is sitting.
    pub fn seat(&self, tile: Tile) -> Option<Facing> {
        match self.character(tile)? {
            b'^' | b'u' => Some(Facing::Up),
            b'v' | b'd' => Some(Facing::Down),
            b'<' | b'l' => Some(Facing::Left),
            b'>' | b'r' => Some(Facing::Right),
            _ => None,
        }
    }

    /// Where the dummies in the training room stand (TRN-1). They block the way too.
    pub fn dummies(&self) -> impl Iterator<Item = Tile> {
        let tiles = self.tiles();
        tiles.filter(|&tile| self.character(tile) == Some(b'X'))
    }

    fn area_at(&self, tile: Tile) -> Option<&Area> {
        self.areas.iter().find(|area| area.contains(tile))
    }

    pub fn area(&self, tile: Tile) -> AreaKind {
        let area = self.area_at(tile);
        area.map_or(AreaKind::LoungeFloor, |area| area.kind)
    }

    /// Tells areas apart. The lounge floor has no number.
    pub fn area_number(&self, tile: Tile) -> Option<usize> {
        self.areas.iter().position(|area| area.contains(tile))
    }

    /// The names of all meeting rooms.
    pub fn meeting_rooms(&self) -> impl Iterator<Item = &str> {
        let areas = self.areas.iter();
        let rooms = areas.filter(|area| area.kind == AreaKind::MeetingRoom);
        rooms.map(|area| area.name.as_str())
    }

    /// The name of the meeting room that a tile is in.
    pub fn meeting_room(&self, tile: Tile) -> Option<&str> {
        let area = self.area_at(tile)?;
        (area.kind == AreaKind::MeetingRoom).then_some(&area.name)
    }

    /// The name of the meeting room that a tile leads into, if it is a doorway. That is
    /// the only way into the room.
    pub fn doorway(&self, tile: Tile) -> Option<&str> {
        if !self.is_free(tile) || self.area_at(tile).is_some() {
            return None;
        }
        let Tile { x, y } = tile;
        let sides = [(x, y - 1), (x, y + 1), (x - 1, y), (x + 1, y)];
        let mut sides = sides.into_iter().map(|(x, y)| Tile { x, y });
        sides.find_map(|side| self.meeting_room(side))
    }

    /// How long it takes to get from a free tile or a seat to a tile next to it.
    /// There is no answer if the way is blocked, or if the tiles are not next to
    /// each other.
    pub fn step_time(&self, from: Tile, to: Tile) -> Option<Duration> {
        // People sit down from the floor, and do not climb from seat to seat.
        let sits_down = self.seat(to).is_some() && self.is_free(from);
        // First, because the numbers can be too big to calculate with otherwise.
        if !self.is_free(to) && !sits_down {
            return None;
        }
        match ((to.x - from.x).abs(), (to.y - from.y).abs()) {
            (1, 0) | (0, 1) => Some(STEP_TIME),
            // Nobody squeezes through between two corners, or cuts one.
            (1, 1) if !sits_down => {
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

    /// A room on the right with a doorway at (3, 1), a table at (1, 2), the
    /// entrance at (1, 1), and two chairs at (1, 3) and (1, 4) that look right.
    pub fn small() -> Map {
        let map = json!({
            "rows": [
                "#######",
                "#E....#",
                "#T.#..#",
                "#>.#..#",
                "#>.#..#",
                "#######",
            ],
            "areas": [
                {
                    "name": "Room",
                    "kind": "meeting_room",
                    "x": 4, "y": 1, "width": 2, "height": 4,
                },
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

        let reached = reachable(&map, entrance[0]);
        for tile in map.tiles() {
            // Nobody can walk on from one seat to another, but every seat has a free
            // tile beside it.
            let can_be_there = map.is_free(tile) || map.seat(tile).is_some();
            assert_eq!(reached.contains(&tile), can_be_there, "{tile:?}");
        }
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
    fn people_sit_down_from_a_free_tile_beside_a_seat() {
        let map = small();
        for (from, to, expected) in [
            (tile(2, 3), tile(1, 3), Some(STEP_TIME)),
            (tile(1, 3), tile(2, 3), Some(STEP_TIME)),
            // Around the corner of the other chair
            (tile(1, 4), tile(2, 3), None),
            // Diagonally, and from too far away
            (tile(2, 2), tile(1, 3), None),
            (tile(2, 1), tile(1, 3), None),
            (tile(4, 3), tile(1, 3), None),
            // From one seat to the next
            (tile(1, 3), tile(1, 4), None),
            // A table is no seat.
            (tile(1, 3), tile(1, 2), None),
        ] {
            assert_eq!(map.step_time(from, to), expected, "{from:?} to {to:?}");
        }
        assert_eq!(map.seat(tile(1, 3)), Some(Facing::Right));
        assert_eq!(map.seat(tile(2, 3)), None);
        assert_eq!(map.seat(tile(1, 2)), None);
        assert_eq!(map.seat(tile(-1, 3)), None);
    }

    #[test]
    fn everyone_can_get_to_the_dummies_in_the_training_room() {
        let map = Map::shipped();
        let dummies: Vec<_> = map.dummies().collect();
        assert!(dummies.len() >= 8);
        for &dummy in &dummies {
            assert_eq!(map.area(dummy), AreaKind::TrainingRoom, "{dummy:?}");
            // Nobody can stand between two of them, so it is always clear which one they hit.
            for (x, y) in (-2..=2).flat_map(|x| (-2..=2).map(move |y| (x, y))) {
                let near = tile(dummy.x + x, dummy.y + y);
                assert!(near == dummy || !dummies.contains(&near), "{dummy:?}");
                let is_beside = x.abs() <= 1 && y.abs() <= 1 && near != dummy;
                assert!(!is_beside || map.is_free(near), "{near:?}");
            }
        }
    }

    #[test]
    fn a_quarter_of_everything_is_in_front_of_someone() {
        let sides = [
            (Facing::Up, tile(5, 4)),
            (Facing::Down, tile(5, 6)),
            (Facing::Left, tile(4, 5)),
            (Facing::Right, tile(6, 5)),
        ];
        for (facing, _) in sides {
            let is_toward = |to| facing.is_toward(tile(5, 5), to);
            assert!(is_toward(tile(5, 5)), "{facing:?}");
            for (side, next) in sides {
                assert_eq!(is_toward(next), side == facing, "{facing:?} to {side:?}");
            }
            let corners = [tile(4, 4), tile(6, 4), tile(4, 6), tile(6, 6)];
            let corners = corners.into_iter().filter(|&corner| is_toward(corner));
            assert_eq!(corners.count(), 2, "{facing:?}");
        }
        assert!(Facing::Up.is_toward(tile(5, 5), tile(6, 3)));
        assert!(!Facing::Up.is_toward(tile(5, 5), tile(7, 4)));
    }

    #[test]
    fn a_doorway_belongs_to_the_lounge_floor() {
        let map = small();
        assert_eq!(map.area(tile(3, 1)), AreaKind::LoungeFloor);
        assert_eq!(map.area(tile(4, 1)), AreaKind::MeetingRoom);
        assert_eq!(map.area_number(tile(3, 1)), None);
        assert_eq!(map.area_number(tile(4, 1)), Some(0));
        assert_eq!(map.meeting_room(tile(3, 1)), None);
        assert_eq!(map.meeting_room(tile(4, 1)), Some("Room"));

        assert_eq!(map.doorway(tile(3, 1)), Some("Room"));
        // In front of it, inside, a wall of the room, and not on the map
        for tile in [tile(2, 1), tile(4, 1), tile(3, 2), tile(i32::MIN, i32::MAX)] {
            assert_eq!(map.doorway(tile), None, "{tile:?}");
        }
    }

    #[test]
    fn every_meeting_room_on_the_shipped_map_has_one_doorway() {
        let map = Map::shipped();
        let mut names: Vec<_> = map.areas.iter().map(|area| &area.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), map.areas.len(), "the names are not unique");

        for room in map.meeting_rooms() {
            let doorways = map.tiles().filter(|&tile| map.doorway(tile) == Some(room));
            assert_eq!(doorways.count(), 1, "{room}");
        }
        // No step leads into a room from anywhere else, or past another door.
        for from in map.tiles().filter(|&tile| map.is_free(tile)) {
            for (x, y) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y))) {
                let to = tile(from.x + x, from.y + y);
                let room = map.meeting_room(to);
                if map.step_time(from, to).is_some() && room != map.meeting_room(from) {
                    let rooms = [room, map.meeting_room(from)];
                    let doors = [map.doorway(from), map.doorway(to)];
                    assert!(rooms == doors, "{from:?} to {to:?}");
                }
            }
        }
    }
}
