//! The cursors and lines on a share (CUR-1, CUR-3). They are only marks, and nobody can do
//! anything else on the screen of someone else (CUR-10).
//!
//! This is what one share remembers, and who on it has to hear of a change. [`crate::visits`]
//! knows who is on it, and keeps it together with the share. So all of it is gone when the share
//! ends, and none of it is ever stored (CUR-11).
//!
//! The web app has the same types in `web/src/marks.svelte.ts`, so change both together.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The width and the height of every shared picture. Apps count in these parts and not in
/// pixels, so that a mark lands on the same spot in a window of any size (CUR-6).
const PARTS: u16 = 10_000;

/// Points that a line can get at once. Apps send several times a second while the user draws,
/// so this is far more than there are.
const MAX_POINTS_AT_ONCE: usize = 100;

/// Points in one line, which is more than half a minute of drawing without a break. Apps begin
/// another line there.
const MAX_LINE_POINTS: usize = 5000;

/// Points on one share. The oldest lines go when there are more, so that lines that are kept
/// cannot use up the memory.
const MAX_POINTS: usize = 50_000;

/// A line counts as this many points at least, because it takes some memory by itself.
const MIN_LINE_POINTS: usize = 10;

/// A spot on the shared picture, counted from the top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(u16, u16)")]
pub struct Point(u16, u16);

impl TryFrom<(u16, u16)> for Point {
    type Error = &'static str;

    fn try_from((x, y): (u16, u16)) -> Result<Self, Self::Error> {
        match x.max(y) <= PARTS {
            true => Ok(Self(x, y)),
            false => Err("the point is not on the picture"),
        }
    }
}

/// What the sharer lets happen on the share (CUR-5, CUR-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    /// Whether the cursors of others show. That of the sharer always does.
    pub cursors: bool,
    /// Whether anyone can draw, the sharer too.
    pub drawing: bool,
    /// Whether lines stay until they are cleared, and do not fade.
    pub keeps_lines: bool,
}

/// What an app does on a share.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// The user points at a spot, or at nothing on the share any more.
    Point { at: Option<Point> },
    /// Adds to the line that the user is drawing, or begins a new one. That moves their cursor
    /// to the last point too.
    Draw {
        /// The app chooses it. Later lines of the same user have higher ones.
        line: u64,
        points: Vec<Point>,
        is_finished: bool,
    },
    /// Takes away all lines of the user.
    Erase,
    /// Takes away the lines of everyone. Only the sharer can do that.
    Clear,
    /// Only the sharer can do this too.
    Allow {
        /// The app counts them, see [`Change::Allowed`].
        request: u64,
        #[serde(flatten)]
        allowed: Allowed,
    },
}

/// What is new on a share, for the apps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// Everything on the share, for someone who has just come to it. Comes again when lines are
    /// kept from now on, and when there is a new block between them and someone else, or one is
    /// gone. Replaces all that their app knew about it, but for lines of the user that the service
    /// has not heard of yet.
    All {
        people: Vec<Member>,
        /// Whether the shared picture has the pointer of the sharer on it already. Then only their
        /// name goes with it, and not a second cursor (CUR-1).
        has_pointer: bool,
        /// As in [`Change::Allowed`].
        request: u64,
        allowed: Allowed,
        cursors: Vec<Cursor>,
        /// The oldest one first.
        lines: Vec<Drawing>,
        /// The number of the latest line of the one who gets this, even if it is gone by now.
        /// The next one needs a higher one.
        last_line: Option<u64>,
    },
    /// Who is on the share now. Those who are not any more have no cursor, and have finished
    /// their line.
    People { people: Vec<Member> },
    /// Without the cursors of others, those that are there disappear. Without drawing, all lines
    /// are finished. If lines are not kept any more, all of them fade as if they had just been
    /// finished.
    Allowed {
        /// The latest [`Action::Allow`] of the sharer. Their app has changed it at once, so it
        /// ignores the answers to all but its last one.
        request: u64,
        #[serde(flatten)]
        allowed: Allowed,
    },
    /// Someone else points at a spot, or at nothing any more.
    Pointed { username: String, at: Option<Point> },
    /// Someone else draws, as in [`Action::Draw`]. Whoever begins a line has finished the last
    /// one.
    Drawn {
        username: String,
        line: u64,
        points: Vec<Point>,
        is_finished: bool,
    },
    /// These lines are gone. They can be from the user of the app, who sees their own lines at
    /// once, because the service did not take them.
    Erased { lines: Vec<LineName> },
}

/// Someone on a share, as others there see them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    pub username: String,
    /// Nobody else on the share has the same one (CUR-2). The apps know what each number looks
    /// like.
    pub color: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cursor {
    pub username: String,
    pub at: Point,
}

/// A line with everything about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Drawing {
    #[serde(flatten)]
    pub name: LineName,
    /// The one that its author had when they began it. They can be gone by now.
    pub color: usize,
    pub points: Vec<Point>,
    /// How long ago it was finished. Not set while it is being drawn.
    pub finished_ms_ago: Option<u64>,
}

/// Tells a line from all others on a share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineName {
    /// Who has drawn it.
    pub username: String,
    pub line: u64,
}

/// What is new, and for whom, by user ID.
pub type News = Vec<(u64, Arc<Change>)>;

/// Someone who is on a share, as [`crate::visits`] knows them.
#[derive(Debug, Clone)]
pub struct Guest<'a> {
    pub user_id: u64,
    pub username: &'a str,
    /// Those who they have blocked.
    pub blocks: &'a HashSet<u64>,
}

/// The cursors and lines on one share.
#[derive(Debug)]
pub struct Board {
    /// How long a finished line stays.
    fade: Duration,
    /// Whether the shared picture has the pointer of the sharer on it already.
    has_pointer: bool,
    allowed: Allowed,
    /// The number of the latest [`Action::Allow`].
    request: u64,
    /// Those who are on the share now, by user ID. The sharer comes first.
    people: Vec<u64>,
    /// Everyone who is on the share, or was.
    known: HashMap<u64, Known>,
    /// The colors that nobody on the share has. The first one has been free for the longest, so
    /// it is the least likely one to belong to a line of someone who has left.
    free: VecDeque<usize>,
    /// The oldest one first.
    lines: Vec<Line>,
}

#[derive(Debug)]
struct Known {
    username: String,
    blocks: HashSet<u64>,
    color: usize,
    cursor: Option<Point>,
    /// The number of their latest line, even if it is gone by now.
    last_line: Option<u64>,
}

#[derive(Debug)]
struct Line {
    /// Their user ID.
    author: u64,
    number: u64,
    color: usize,
    points: Vec<Point>,
    /// Not set while it is being drawn.
    finished_at: Option<Instant>,
}

impl Line {
    fn size(&self) -> usize {
        self.points.len().max(MIN_LINE_POINTS)
    }
}

impl Board {
    /// There have to be as many colors as people who can be on the share.
    pub fn new(colors: usize, fade: Duration, has_pointer: bool) -> Self {
        Self {
            fade,
            has_pointer,
            allowed: Allowed {
                cursors: true,
                drawing: true,
                keeps_lines: false,
            },
            request: 0,
            people: Vec::new(),
            known: HashMap::new(),
            free: (0..colors).collect(),
            lines: Vec::new(),
        }
    }

    /// Notes who is on the share from now on, with the sharer first, and who has blocked whom.
    /// Whoever comes back gets their last color again, if it is still free.
    pub fn set_people(&mut self, guests: &[Guest], now: Instant) -> News {
        let authors: Vec<_> = self.known.keys().copied().collect();
        let seen = |board: &Self, id: u64| -> Vec<_> {
            let authors = authors.iter();
            authors.map(|&author| board.sees(id, author)).collect()
        };
        let last: HashMap<_, _> = self
            .people
            .iter()
            .map(|&id| (id, (self.members(id), seen(self, id))))
            .collect();
        let is_here = |user_id: &u64| guests.iter().any(|guest| guest.user_id == *user_id);
        let (_, left): (Vec<_>, Vec<_>) = self.people.iter().copied().partition(is_here);
        for user_id in left {
            self.release(user_id, now);
            self.free.push_back(self.known[&user_id].color);
        }
        let before = std::mem::take(&mut self.people);
        for guest in guests {
            let is_new = !before.contains(&guest.user_id);
            let last = self.known.get(&guest.user_id);
            let color = match last {
                Some(known) if !is_new => known.color,
                _ => {
                    let is_last = |&color: &usize| last.is_some_and(|last| last.color == color);
                    let index = self.free.iter().position(is_last).unwrap_or(0);
                    // There are as many colors as people, so one is always free.
                    let Some(color) = self.free.remove(index) else {
                        continue;
                    };
                    color
                }
            };
            let known = Known {
                username: guest.username.to_owned(),
                blocks: guest.blocks.clone(),
                color,
                cursor: last.and_then(|last| last.cursor),
                last_line: last.and_then(|last| last.last_line),
            };
            self.known.insert(guest.user_id, known);
            self.people.push(guest.user_id);
        }

        let mut news = News::new();
        for user_id in self.people.clone() {
            match last.get(&user_id) {
                // After a block, or once it is undone, there are other lines to see too.
                Some((_, last_seen)) if *last_seen != seen(self, user_id) => {
                    news.extend(self.all(user_id, now));
                }
                Some((last, _)) => {
                    let people = self.members(user_id);
                    if people != *last {
                        news.push((user_id, Arc::new(Change::People { people })));
                    }
                }
                None => news.extend(self.all(user_id, now)),
            }
        }
        news
    }

    /// Everything on the share, for someone who is on it.
    pub fn all(&mut self, user_id: u64, now: Instant) -> News {
        self.forget_faded(now);
        let cursors = self.people.iter().filter(|&&id| self.sees(user_id, id));
        let cursors = cursors.filter_map(|id| {
            let Known {
                username, cursor, ..
            } = &self.known[id];
            let username = username.clone();
            cursor.map(|at| Cursor { username, at })
        });
        let lines = self.lines.iter();
        let lines = lines.filter(|line| self.sees(user_id, line.author));
        let lines = lines.map(|line| Drawing {
            name: self.name(line.author, line.number),
            color: line.color,
            points: line.points.clone(),
            finished_ms_ago: line
                .finished_at
                .map(|at| now.saturating_duration_since(at).as_millis() as u64),
        });
        let all = Change::All {
            people: self.members(user_id),
            has_pointer: self.has_pointer,
            request: self.request,
            allowed: self.allowed,
            cursors: cursors.collect(),
            lines: lines.collect(),
            last_line: self.known.get(&user_id).and_then(|known| known.last_line),
        };
        vec![(user_id, Arc::new(all))]
    }

    /// Takes the cursor of someone off the share, and finishes their line, because their app is
    /// gone. They are still on it with another one.
    pub fn let_go(&mut self, user_id: u64, now: Instant) -> News {
        if !self.people.contains(&user_id) {
            return News::new();
        }
        let (had_cursor, line) = self.release(user_id, now);
        let username = || self.known[&user_id].username.clone();
        let mut news = News::new();
        if had_cursor {
            let (username, at) = (username(), None);
            news.extend(self.tell_others(user_id, Change::Pointed { username, at }));
        }
        if let Some(line) = line {
            let drawn = Change::Drawn {
                username: username(),
                line,
                points: Vec::new(),
                is_finished: true,
            };
            news.extend(self.tell_others(user_id, drawn));
        }
        news
    }

    /// Does what the app of someone asks for, if they are on the share and may do it.
    pub fn act(&mut self, user_id: u64, action: Action, now: Instant) -> News {
        if !self.people.contains(&user_id) {
            return News::new();
        }
        self.forget_faded(now);
        let is_sharer = self.people.first() == Some(&user_id);
        match action {
            Action::Point { at } if is_sharer || self.allowed.cursors => self.point(user_id, at),
            Action::Draw {
                line,
                points,
                is_finished,
            } => self.draw(user_id, line, points, is_finished, now),
            Action::Erase => self.erase(|line| line.author == user_id),
            Action::Clear if is_sharer => self.erase(|_| true),
            Action::Allow { request, allowed } if is_sharer => self.allow(request, allowed, now),
            Action::Point { .. } | Action::Clear | Action::Allow { .. } => News::new(),
        }
    }

    /// Tells the sharer that an [`Action::Allow`] was not done, or their app would show something
    /// else than what is.
    pub fn refuse(&mut self, user_id: u64, request: u64) -> News {
        if self.people.first() != Some(&user_id) {
            return News::new();
        }
        self.request = request;
        vec![(user_id, Arc::new(self.rules()))]
    }

    fn rules(&self) -> Change {
        Change::Allowed {
            request: self.request,
            allowed: self.allowed,
        }
    }

    fn point(&mut self, user_id: u64, at: Option<Point>) -> News {
        let Some(known) = self.known.get_mut(&user_id) else {
            return News::new();
        };
        if known.cursor == at {
            return News::new();
        }
        known.cursor = at;
        let username = known.username.clone();
        self.tell_others(user_id, Change::Pointed { username, at })
    }

    fn draw(
        &mut self,
        user_id: u64,
        number: u64,
        mut points: Vec<Point>,
        is_finished: bool,
        now: Instant,
    ) -> News {
        let is_sharer = self.people.first() == Some(&user_id);
        let Some(known) = self.known.get_mut(&user_id) else {
            return News::new();
        };
        points.truncate(MAX_POINTS_AT_ONCE);
        if known.last_line.is_none_or(|last| number > last) {
            known.last_line = Some(number);
            let color = known.color;
            if self.allowed.drawing && !points.is_empty() {
                // The others know this too, because they hear of the new one.
                self.finish(user_id, now);
                self.lines.push(Line {
                    author: user_id,
                    number,
                    color,
                    points: Vec::new(),
                    finished_at: None,
                });
            }
        }
        let is_it = |line: &&mut Line| line.author == user_id && line.number == number;
        let Some(line) = self.lines.iter_mut().rev().find(is_it) else {
            // It was erased, or never taken. The author would be the only one who sees it.
            return self.tell_erased(&[(user_id, number)], |id| id == user_id);
        };
        if line.finished_at.is_some() || points.is_empty() && !is_finished {
            return News::new();
        }
        points.truncate(MAX_LINE_POINTS - line.points.len());
        line.points.extend_from_slice(&points);
        line.finished_at = is_finished.then_some(now);

        let known = self.known.get_mut(&user_id);
        if let (Some(known), Some(&last)) = (known, points.last())
            && (is_sharer || self.allowed.cursors)
        {
            known.cursor = Some(last);
        }
        let drawn = Change::Drawn {
            username: self.known[&user_id].username.clone(),
            line: number,
            points,
            is_finished,
        };
        let mut news = self.tell_others(user_id, drawn);
        news.extend(self.make_room());
        news
    }

    fn allow(&mut self, request: u64, allowed: Allowed, now: Instant) -> News {
        self.request = request;
        let last = std::mem::replace(&mut self.allowed, allowed);
        if last == allowed {
            return News::new();
        }
        if !allowed.cursors {
            for user_id in self.people.iter().skip(1) {
                if let Some(known) = self.known.get_mut(user_id) {
                    known.cursor = None;
                }
            }
        }
        for line in &mut self.lines {
            let has_to_finish = !allowed.drawing && line.finished_at.is_none();
            let starts_to_fade = last.keeps_lines && !allowed.keeps_lines;
            if has_to_finish || starts_to_fade && line.finished_at.is_some() {
                line.finished_at = Some(now);
            }
        }
        let people = self.people.clone();
        if allowed.keeps_lines && !last.keeps_lines {
            // Some lines can be about to fade, and each app has a slightly different time for
            // that. From now on it would matter which of them are still there.
            return people.iter().flat_map(|&id| self.all(id, now)).collect();
        }
        let change = Arc::new(self.rules());
        people.iter().map(|&id| (id, change.clone())).collect()
    }

    /// Takes away some of the lines, and tells everyone who sees them, also their authors.
    fn erase(&mut self, is_erased: impl Fn(&Line) -> bool) -> News {
        let erased = self.lines.iter().filter(|line| is_erased(line));
        let erased: Vec<_> = erased.map(|line| (line.author, line.number)).collect();
        self.lines.retain(|line| !is_erased(line));
        self.tell_erased(&erased, |_| true)
    }

    /// Takes away the oldest finished lines if there are too many.
    fn make_room(&mut self) -> News {
        let mut excess = self.lines.iter().map(Line::size).sum::<usize>();
        let mut erased = Vec::new();
        self.lines.retain(|line| {
            let goes = excess > MAX_POINTS && line.finished_at.is_some();
            if goes {
                excess -= line.size();
                erased.push((line.author, line.number));
            }
            !goes
        });
        self.tell_erased(&erased, |_| true)
    }

    /// Forgets the lines that nobody sees any more. The apps know by themselves when that is.
    fn forget_faded(&mut self, now: Instant) {
        if self.allowed.keeps_lines {
            return;
        }
        let has_faded = |at: Instant| now.saturating_duration_since(at) >= self.fade;
        self.lines
            .retain(|line| !line.finished_at.is_some_and(has_faded));
    }

    /// Removes the cursor of someone, and finishes their line. Returns whether they had a cursor,
    /// and the number of the line.
    fn release(&mut self, user_id: u64, now: Instant) -> (bool, Option<u64>) {
        let known = self.known.get_mut(&user_id);
        let cursor = known.and_then(|known| known.cursor.take());
        (cursor.is_some(), self.finish(user_id, now))
    }

    /// Finishes the line that someone is drawing, if there is one, and returns its number.
    fn finish(&mut self, user_id: u64, now: Instant) -> Option<u64> {
        let mut lines = self.lines.iter_mut().rev();
        let line = lines.find(|line| line.author == user_id && line.finished_at.is_none())?;
        line.finished_at = Some(now);
        Some(line.number)
    }

    /// Whether someone may see the marks of someone else. A block keeps them apart, even if both
    /// are connected to the sharer (MOD-1).
    fn sees(&self, viewer: u64, author: u64) -> bool {
        let has_block = |one: u64, other: u64| {
            let known = self.known.get(&one);
            known.is_some_and(|known| known.blocks.contains(&other))
        };
        !has_block(viewer, author) && !has_block(author, viewer)
    }

    /// The people on the share who someone may know about.
    fn members(&self, viewer: u64) -> Vec<Member> {
        let people = self.people.iter().filter(|&&id| self.sees(viewer, id));
        let members = people.map(|id| Member {
            username: self.known[id].username.clone(),
            color: self.known[id].color,
        });
        members.collect()
    }

    fn name(&self, author: u64, line: u64) -> LineName {
        LineName {
            username: self.known[&author].username.clone(),
            line,
        }
    }

    /// Tells what someone has done to everyone else who may see it.
    fn tell_others(&self, author: u64, change: Change) -> News {
        let change = Arc::new(change);
        let others = self.people.iter().filter(|&&id| id != author);
        let others = others.filter(|&&id| self.sees(id, author));
        others.map(|&id| (id, change.clone())).collect()
    }

    /// Tells some of the people which lines are gone, unless they have never seen them.
    fn tell_erased(&self, erased: &[(u64, u64)], is_told: impl Fn(u64) -> bool) -> News {
        let people = self.people.iter().copied().filter(|&id| is_told(id));
        let news = people.filter_map(|id| {
            let lines = erased.iter().filter(|(author, _)| self.sees(id, *author));
            let lines = lines.map(|&(author, line)| self.name(author, line));
            let lines: Vec<_> = lines.collect();
            (!lines.is_empty()).then(|| (id, Arc::new(Change::Erased { lines })))
        });
        news.collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FADE: Duration = Duration::from_secs(5);
    const MILLISECOND: Duration = Duration::from_millis(1);

    const SHARER: u64 = 1;

    static NOBODY: std::sync::LazyLock<HashSet<u64>> = std::sync::LazyLock::new(HashSet::new);

    const EVERYTHING: Allowed = Allowed {
        cursors: true,
        drawing: true,
        keeps_lines: false,
    };

    const KEEPING: Allowed = Allowed {
        keeps_lines: true,
        ..EVERYTHING
    };

    fn allow(allowed: Allowed) -> Action {
        Action::Allow {
            request: 1,
            allowed,
        }
    }

    fn name(user_id: u64) -> &'static str {
        ["one", "two", "three", "four", "five"][user_id as usize - 1]
    }

    fn guests(user_ids: &[u64]) -> Vec<Guest<'static>> {
        let guest = |&user_id: &u64| Guest {
            user_id,
            username: name(user_id),
            blocks: &NOBODY,
        };
        user_ids.iter().map(guest).collect()
    }

    /// The share of the first one, with everyone else on it.
    fn board(user_ids: &[u64], now: Instant) -> Board {
        let mut board = Board::new(5, FADE, false);
        board.set_people(&guests(user_ids), now);
        board
    }

    fn at(x: u16) -> Point {
        Point(x, 7)
    }

    fn point(x: u16) -> Action {
        Action::Point { at: Some(at(x)) }
    }

    fn draw(line: u64, points: &[u16], is_finished: bool) -> Action {
        Action::Draw {
            line,
            points: points.iter().map(|&x| at(x)).collect(),
            is_finished,
        }
    }

    fn drawn(user_id: u64, line: u64, points: &[u16], is_finished: bool) -> Change {
        Change::Drawn {
            username: name(user_id).to_owned(),
            line,
            points: points.iter().map(|&x| at(x)).collect(),
            is_finished,
        }
    }

    fn pointed(user_id: u64, x: Option<u16>) -> Change {
        Change::Pointed {
            username: name(user_id).to_owned(),
            at: x.map(at),
        }
    }

    fn erased(lines: &[(u64, u64)]) -> Change {
        let line = |&(author, line): &(u64, u64)| LineName {
            username: name(author).to_owned(),
            line,
        };
        Change::Erased {
            lines: lines.iter().map(line).collect(),
        }
    }

    /// Everyone who was told something, in order, and what that was if it is the same for all.
    fn told(news: News) -> (Vec<u64>, Option<Change>) {
        let change = news.first().map(|(_, change)| (**change).clone());
        let is_same = |(_, other): &(u64, Arc<Change>)| Some(&**other) == change.as_ref();
        assert!(news.iter().all(is_same), "{news:?}");
        (news.into_iter().map(|(id, _)| id).collect(), change)
    }

    /// The colors on the share as someone knows them, by username.
    fn colors(board: &Board, viewer: u64) -> Vec<(&'static str, usize)> {
        let members = board.members(viewer).into_iter();
        let known = ["one", "two", "three", "four", "five"];
        let colors = members.map(|member| {
            let name = known.into_iter().find(|name| *name == member.username);
            (name.unwrap(), member.color)
        });
        colors.collect()
    }

    /// The lines that someone sees who comes now, with the number of points in each.
    fn lines(board: &mut Board, viewer: u64, now: Instant) -> Vec<(String, u64, usize)> {
        let all = board.all(viewer, now);
        let Change::All { lines, .. } = &*all[0].1 else {
            panic!("not everything: {all:?}");
        };
        let lines = lines.iter();
        let lines = lines.map(|line| {
            (
                line.name.username.clone(),
                line.name.line,
                line.points.len(),
            )
        });
        lines.collect()
    }

    fn expected(lines: &[(u64, u64, usize)]) -> Vec<(String, u64, usize)> {
        let lines = lines.iter();
        lines
            .map(|&(author, line, count)| (name(author).to_owned(), line, count))
            .collect()
    }

    #[test]
    fn nobody_has_the_color_of_someone_else() {
        let now = Instant::now();
        let mut board = Board::new(3, FADE, false);
        let everything = |people: &[(&str, usize)]| {
            let member = |&(name, color): &(&str, usize)| Member {
                username: name.to_owned(),
                color,
            };
            people.iter().map(member).collect::<Vec<_>>()
        };
        let (who, change) = told(board.set_people(&guests(&[1, 2]), now));
        assert_eq!(who, [1, 2]);
        let all = Change::All {
            people: everything(&[("one", 0), ("two", 1)]),
            has_pointer: false,
            request: 0,
            allowed: EVERYTHING,
            cursors: vec![],
            lines: vec![],
            last_line: None,
        };
        assert_eq!(change, Some(all));
        // The same people are no news.
        assert!(board.set_people(&guests(&[1, 2]), now).is_empty());

        // Those who leave are not told, and the others only learn who is there.
        let (who, change) = told(board.set_people(&guests(&[1]), now));
        let people = everything(&[("one", 0)]);
        assert_eq!((who, change), (vec![1], Some(Change::People { people })));
        // The color that was never used comes first, and then the one that is free for longer.
        board.set_people(&guests(&[1, 3]), now);
        assert_eq!(colors(&board, 1), [("one", 0), ("three", 2)]);
        // Whoever comes back is as before.
        board.set_people(&guests(&[1, 3, 2]), now);
        assert_eq!(colors(&board, 1), [("one", 0), ("three", 2), ("two", 1)]);
        // Unless someone else has the color by now.
        board.set_people(&guests(&[1, 3]), now);
        board.set_people(&guests(&[1, 3, 4]), now);
        board.set_people(&guests(&[1, 4]), now);
        board.set_people(&guests(&[1, 4, 2]), now);
        assert_eq!(colors(&board, 1), [("one", 0), ("four", 1), ("two", 2)]);
    }

    #[test]
    fn everyone_else_sees_a_cursor_and_a_line_grow() {
        let now = Instant::now();
        let mut board = board(&[1, 2, 3], now);
        let news = told(board.act(2, point(5), now));
        assert_eq!(news, (vec![1, 3], Some(pointed(2, Some(5)))));
        assert!(board.act(2, point(5), now).is_empty());

        // The sharer can draw too (CUR-4).
        for (author, others) in [(2, [1, 3]), (SHARER, [2, 3])] {
            let news = told(board.act(author, draw(1, &[1, 2], false), now));
            assert_eq!(
                news,
                (others.to_vec(), Some(drawn(author, 1, &[1, 2], false)))
            );
            let news = told(board.act(author, draw(1, &[3], true), now));
            assert_eq!(news, (others.to_vec(), Some(drawn(author, 1, &[3], true))));
            // It is finished.
            assert!(board.act(author, draw(1, &[4], true), now).is_empty());
        }
        let two = expected(&[(2, 1, 3), (SHARER, 1, 3)]);
        assert_eq!(lines(&mut board, 3, now), two);

        let news = told(board.act(2, Action::Point { at: None }, now));
        assert_eq!(news, (vec![1, 3], Some(pointed(2, None))));
        // Someone who is not on the share cannot do anything.
        for action in [point(1), draw(1, &[1], true), Action::Erase, Action::Clear] {
            assert!(board.act(4, action, now).is_empty());
        }
        assert_eq!(lines(&mut board, 3, now), two);
    }

    #[test]
    fn whoever_comes_later_gets_everything() {
        let start = Instant::now();
        let mut board = board(&[1, 2], start);
        board.act(2, draw(7, &[1, 2], true), start);
        board.act(1, draw(1, &[3], false), start);
        let now = start + Duration::from_secs(2);
        let news = board.set_people(&guests(&[1, 2, 3]), now);
        let (_, change) = news.iter().find(|(id, _)| *id == 3).unwrap();
        let json = serde_json::to_value(&**change).unwrap();
        let expected = json!({
            "change": "all",
            "people": [
                { "username": "one", "color": 0 },
                { "username": "two", "color": 1 },
                { "username": "three", "color": 2 },
            ],
            "has_pointer": false,
            "request": 0,
            "allowed": { "cursors": true, "drawing": true, "keeps_lines": false },
            "cursors": [{ "username": "one", "at": [3, 7] }, { "username": "two", "at": [2, 7] }],
            "lines": [
                {
                    "username": "two", "line": 7, "color": 1,
                    "points": [[1, 7], [2, 7]], "finished_ms_ago": 2000,
                },
                {
                    "username": "one", "line": 1, "color": 0,
                    "points": [[3, 7]], "finished_ms_ago": null,
                },
            ],
            "last_line": null,
        });
        assert_eq!(json, expected);

        // Whoever comes back learns where their numbers go on, even if all lines are gone.
        board.act(SHARER, Action::Clear, now);
        let news = board.all(2, now);
        let json = serde_json::to_value(&*news[0].1).unwrap();
        assert_eq!(
            (&json["lines"], &json["last_line"]),
            (&json!([]), &json!(7))
        );
    }

    #[test]
    fn everyone_learns_that_the_picture_has_the_pointer_of_the_sharer() {
        let now = Instant::now();
        for has_pointer in [false, true] {
            let mut board = Board::new(5, FADE, has_pointer);
            let mut news = board.set_people(&guests(&[1, 2]), now);
            news.extend(board.set_people(&guests(&[1, 2, 3]), now));
            // Lines that are kept come with everything else.
            news.extend(board.act(SHARER, allow(KEEPING), now));
            let all = news.iter().filter_map(|(id, change)| match **change {
                Change::All { has_pointer, .. } => Some((*id, has_pointer)),
                _ => None,
            });
            let expected = [1, 2, 3, 1, 2, 3].map(|id| (id, has_pointer));
            assert_eq!(all.collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_line_fades_after_it_is_finished_unless_lines_are_kept() {
        let start = Instant::now();
        let mut board = board(&[1, 2], start);
        board.act(2, draw(1, &[1], true), start);
        board.act(2, draw(2, &[1], false), start);
        let soon = start + FADE - MILLISECOND;
        assert_eq!(lines(&mut board, 1, soon).len(), 2);
        // The one that is still being drawn stays.
        let unfinished = expected(&[(2, 2, 1)]);
        assert_eq!(lines(&mut board, 1, start + FADE), unfinished);

        let now = start + FADE;
        // Everyone learns which ones are left, because their own time can be a little different.
        let news = board.act(SHARER, allow(KEEPING), now);
        let who: Vec<_> = news.iter().map(|(id, _)| *id).collect();
        assert_eq!(who, [1, 2]);
        for (_, change) in &news {
            let Change::All { allowed, lines, .. } = &**change else {
                panic!("not everything: {change:?}");
            };
            assert_eq!((*allowed, lines.len()), (KEEPING, 1));
        }
        assert!(board.act(SHARER, allow(KEEPING), now).is_empty());
        board.act(2, draw(2, &[2], true), now);
        let later = now + 100 * FADE;
        assert_eq!(lines(&mut board, 1, later), expected(&[(2, 2, 2)]));

        // From here on, it is as if it had just been finished.
        let news = told(board.act(SHARER, allow(EVERYTHING), later));
        let expected = Change::Allowed {
            request: 1,
            allowed: EVERYTHING,
        };
        assert_eq!(news, (vec![1, 2], Some(expected)));
        let soon = later + FADE - MILLISECOND;
        assert_eq!(lines(&mut board, 1, soon).len(), 1);
        assert_eq!(lines(&mut board, 1, later + FADE), []);
    }

    #[test]
    fn everyone_erases_their_own_lines_and_only_the_sharer_those_of_others() {
        let now = Instant::now();
        let mut board = board(&[1, 2, 3], now);
        for (author, line) in [(1, 1), (2, 1), (3, 1), (2, 2)] {
            board.act(author, draw(line, &[1], true), now);
        }
        let news = told(board.act(2, Action::Erase, now));
        assert_eq!(news, (vec![1, 2, 3], Some(erased(&[(2, 1), (2, 2)]))));
        assert!(board.act(2, Action::Erase, now).is_empty());

        // The others cannot do what only the sharer can.
        let nothing = Allowed {
            cursors: false,
            drawing: false,
            keeps_lines: true,
        };
        for action in [Action::Clear, allow(nothing)] {
            assert!(board.act(2, action, now).is_empty());
        }
        let left = expected(&[(1, 1, 1), (3, 1, 1)]);
        assert_eq!(lines(&mut board, 2, now), left);
        assert_eq!(board.allowed, EVERYTHING);

        let news = told(board.act(SHARER, Action::Clear, now));
        assert_eq!(news, (vec![1, 2, 3], Some(erased(&[(1, 1), (3, 1)]))));
        assert_eq!(lines(&mut board, 2, now), []);
    }

    #[test]
    fn an_erased_line_does_not_come_back() {
        let now = Instant::now();
        let mut board = board(&[1, 2, 3], now);
        board.act(2, draw(5, &[1], false), now);
        board.act(SHARER, Action::Clear, now);
        // The app did not know about it yet. Only this one needs to hear of it again.
        for line in [5, 4] {
            let news = told(board.act(2, draw(line, &[2], true), now));
            assert_eq!(news, (vec![2], Some(erased(&[(2, line)]))));
        }
        assert_eq!(lines(&mut board, 1, now), []);

        // The next one is fine, and finishes the one before it.
        board.act(2, draw(6, &[1], false), now);
        board.act(2, draw(7, &[1], false), now);
        board.act(2, draw(6, &[2], false), now);
        let both = expected(&[(2, 6, 1), (2, 7, 1)]);
        assert_eq!(lines(&mut board, 1, now), both);
        assert_eq!(lines(&mut board, 1, now + FADE), expected(&[(2, 7, 1)]));

        // One that is not taken does not finish it, because the others would not know.
        let news = told(board.act(2, draw(8, &[], false), now));
        assert_eq!(news, (vec![2], Some(erased(&[(2, 8)]))));
        assert_eq!(lines(&mut board, 1, now + FADE), expected(&[(2, 7, 1)]));
        let news = told(board.act(SHARER, Action::Clear, now + FADE));
        assert_eq!(news, (vec![1, 2, 3], Some(erased(&[(2, 7)]))));
    }

    #[test]
    fn the_sharer_learns_what_was_not_done() {
        let now = Instant::now();
        let mut board = board(&[1, 2], now);
        let news = told(board.refuse(SHARER, 9));
        let as_before = Change::Allowed {
            request: 9,
            allowed: EVERYTHING,
        };
        assert_eq!(news, (vec![1], Some(as_before)));
        assert!(board.refuse(2, 9).is_empty());
        assert!(board.refuse(3, 9).is_empty());
    }

    #[test]
    fn the_sharer_turns_off_the_cursors_of_others_and_drawing() {
        let now = Instant::now();
        let mut board = board(&[1, 2], now);
        for user_id in [1, 2] {
            board.act(user_id, draw(1, &[1], false), now);
        }
        let nothing = Allowed {
            cursors: false,
            drawing: false,
            keeps_lines: false,
        };
        board.act(SHARER, allow(nothing), now);
        // Everything that was being drawn is finished.
        assert_eq!(lines(&mut board, 1, now), expected(&[(1, 1, 1), (2, 1, 1)]));
        assert_eq!(lines(&mut board, 1, now + FADE), []);

        // Nobody can draw, not even the sharer, who still has a cursor.
        for user_id in [1, 2] {
            let news = told(board.act(user_id, draw(2, &[1], false), now));
            assert_eq!(news, (vec![user_id], Some(erased(&[(user_id, 2)]))));
        }
        assert!(board.act(2, point(4), now).is_empty());
        let news = told(board.act(SHARER, point(4), now));
        assert_eq!(news, (vec![2], Some(pointed(1, Some(4)))));
        let cursors = |board: &mut Board| match &*board.all(1, now)[0].1 {
            Change::All { cursors, .. } => cursors.clone(),
            other => panic!("not everything: {other:?}"),
        };
        let own = Cursor {
            username: "one".to_owned(),
            at: at(4),
        };
        assert_eq!(cursors(&mut board), std::slice::from_ref(&own));

        // Drawing does not bring back the cursor of someone else.
        let only_drawing = Allowed {
            drawing: true,
            ..nothing
        };
        board.act(SHARER, allow(only_drawing), now);
        // The app has not begun this one again since then, so nobody would see all of it.
        let news = told(board.act(2, draw(2, &[2], false), now));
        assert_eq!(news, (vec![2], Some(erased(&[(2, 2)]))));
        board.act(2, draw(3, &[1], true), now);
        assert_eq!(cursors(&mut board), [own]);
    }

    #[test]
    fn whoever_leaves_takes_only_the_cursor_with_them() {
        let now = Instant::now();
        let mut board = board(&[1, 2, 3], now);
        board.act(SHARER, allow(KEEPING), now);
        board.act(2, draw(1, &[1], false), now);
        board.set_people(&guests(&[1, 3]), now);
        let all = board.all(3, now);
        let Change::All { cursors, lines, .. } = &*all[0].1 else {
            panic!("not everything: {all:?}");
        };
        assert_eq!(cursors, &[]);
        assert_eq!(lines[0].finished_ms_ago, Some(0));

        // It is still theirs when they come back.
        board.set_people(&guests(&[1, 3, 2]), now);
        let news = told(board.act(2, Action::Erase, now));
        assert_eq!(news, (vec![1, 3, 2], Some(erased(&[(2, 1)]))));

        // Someone who goes on with another device has not left.
        board.act(2, draw(2, &[1], false), now);
        let news = board.let_go(2, now);
        let changes: Vec<_> = news.iter().map(|(id, change)| (*id, &**change)).collect();
        let (gone, finished) = (pointed(2, None), drawn(2, 2, &[], true));
        let both = [(1, &gone), (3, &gone), (1, &finished), (3, &finished)];
        assert_eq!(changes, both);
        assert!(board.let_go(2, now).is_empty());
        assert!(board.let_go(4, now).is_empty());
    }

    #[test]
    fn a_block_hides_two_people_from_each_other() {
        let now = Instant::now();
        // It does not matter which of them has blocked the other.
        for (blocker, blocked) in [(2, 3), (3, 2)] {
            let blocks = HashSet::from([blocked]);
            let mut board = Board::new(5, FADE, false);
            let mut everyone = guests(&[1, 2, 3]);
            let guest = everyone.iter_mut().find(|guest| guest.user_id == blocker);
            guest.unwrap().blocks = &blocks;
            board.set_people(&everyone[..2], now);
            // Nothing tells the second one that there is a third.
            let news = board.set_people(&everyone, now);
            let who: Vec<_> = news.iter().map(|(id, _)| *id).collect();
            assert_eq!(who, [1, 3]);
            assert_eq!(colors(&board, 1), [("one", 0), ("two", 1), ("three", 2)]);
            assert_eq!(colors(&board, 2), [("one", 0), ("two", 1)]);
            assert_eq!(colors(&board, 3), [("one", 0), ("three", 2)]);

            for author in [2, 3] {
                assert_eq!(told(board.act(author, point(1), now)).0, [1]);
                let news = board.act(author, draw(1, &[1], true), now);
                assert_eq!(told(news).0, [1]);
                assert_eq!(lines(&mut board, author, now).len(), 1);
            }
            assert_eq!(lines(&mut board, 1, now).len(), 2);
            let news = board.act(SHARER, Action::Clear, now);
            let news: Vec<_> = news.iter().map(|(id, change)| (*id, &**change)).collect();
            let [all, second, third] = [&[(2, 1), (3, 1)][..], &[(2, 1)], &[(3, 1)]].map(erased);
            assert_eq!(news, [(1, &all), (2, &second), (3, &third)]);
        }
    }

    #[test]
    fn a_new_block_takes_away_what_was_there_until_it_is_undone() {
        let now = Instant::now();
        for (blocker, blocked) in [(2, 3), (3, 2)] {
            let mut board = board(&[1, 2, 3], now);
            for author in [1, 2, 3] {
                board.act(author, draw(1, &[1], true), now);
            }
            let blocks = HashSet::from([blocked]);
            let mut everyone = guests(&[1, 2, 3]);
            everyone[blocker as usize - 1].blocks = &blocks;
            let seen = |change: &Change| match change {
                Change::All {
                    people,
                    cursors,
                    lines,
                    ..
                } => {
                    let people = people.iter().map(|member| member.username.clone());
                    let people: Vec<_> = people.collect();
                    let mut pointing: Vec<_> = cursors.iter().map(|c| c.username.clone()).collect();
                    pointing.sort_by_key(|name| people.iter().position(|other| other == name));
                    assert_eq!(pointing, people);
                    let authors = lines.iter().map(|line| line.name.username.clone());
                    assert!(authors.eq(people.iter().cloned()));
                    people
                }
                other => panic!("not everything: {other:?}"),
            };
            // The sharer still sees both, so there is nothing to tell them.
            let news = board.set_people(&everyone, now);
            let news: Vec<_> = news.iter().map(|(id, all)| (*id, seen(all))).collect();
            let [one, two, three] = ["one", "two", "three"].map(str::to_owned);
            let second = (2, vec![one.clone(), two.clone()]);
            assert_eq!(news, [second, (3, vec![one.clone(), three.clone()])]);
            assert!(board.set_people(&everyone, now).is_empty());

            let news = board.set_people(&guests(&[1, 2, 3]), now);
            let news: Vec<_> = news.iter().map(|(id, all)| (*id, seen(all))).collect();
            let everyone = vec![one, two, three];
            assert_eq!(news, [(2, everyone.clone()), (3, everyone)]);
        }
    }

    #[test]
    fn lines_that_are_kept_do_not_use_up_the_memory() {
        let now = Instant::now();
        let mut board = board(&[1, 2], now);
        board.act(SHARER, allow(KEEPING), now);
        let points = [1; MAX_POINTS_AT_ONCE + 1];
        // One line only gets so long.
        for _ in 0..2 * MAX_LINE_POINTS / MAX_POINTS_AT_ONCE {
            board.act(2, draw(1, &points, false), now);
        }
        board.act(2, draw(1, &[1], true), now);
        assert_eq!(
            lines(&mut board, 1, now),
            expected(&[(2, 1, MAX_LINE_POINTS)])
        );

        // The oldest one goes first, and everyone hears of it.
        let count = (MAX_POINTS - MAX_LINE_POINTS) / MAX_POINTS_AT_ONCE;
        for line in 0..count as u64 {
            board.act(SHARER, draw(line, &points, true), now);
        }
        assert_eq!(lines(&mut board, 1, now).len(), count + 1);
        let news = board.act(SHARER, draw(count as u64, &[1], false), now);
        let gone = erased(&[(2, 1)]);
        let who = news.iter().filter(|(_, change)| **change == gone);
        assert_eq!(who.map(|(id, _)| *id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(lines(&mut board, 1, now).len(), count + 1);

        // Many short ones need memory too.
        for line in 1000..1000 + MAX_POINTS as u64 / 5 {
            board.act(SHARER, draw(line, &[1], true), now);
        }
        let most = MAX_POINTS / MIN_LINE_POINTS;
        assert_eq!(lines(&mut board, 1, now).len(), most);
    }

    #[test]
    fn a_point_is_always_on_the_picture() {
        let read = |json: serde_json::Value| serde_json::from_value::<Action>(json).ok();
        let action = |points: serde_json::Value| json!({ "action": "draw", "line": 1, "points": points, "is_finished": true });
        let line = Action::Draw {
            line: 1,
            points: vec![Point(0, 0), Point(PARTS, PARTS)],
            is_finished: true,
        };
        assert_eq!(read(action(json!([[0, 0], [10_000, 10_000]]))), Some(line));
        for points in [
            json!([[0, 10_001]]),
            json!([[70_000, 0]]),
            json!([[-1, 0]]),
            json!([[0.5, 0]]),
            json!([[1]]),
            json!([1, 2]),
        ] {
            assert_eq!(read(action(points.clone())), None, "{points}");
        }
        let nowhere = json!({ "action": "point", "at": null });
        assert_eq!(read(nowhere), Some(Action::Point { at: None }));
    }
}
