import file from './map.json'

/**
 * The map that everyone in the lounge walks on (MAP-1). The service has the same
 * file, and the same rules for steps in `src/map.rs`. So change both together, or
 * the service puts people back who have done nothing wrong.
 */
export const map = file

/** A place on the map, counted from the top left. */
export interface Tile {
  x: number
  y: number
}

export type Facing = 'up' | 'down' | 'left' | 'right'

/** How far each direction goes. */
export const directions: Record<Facing, Tile> = {
  up: { x: 0, y: -1 },
  down: { x: 0, y: 1 },
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
}

export const width = map.rows[0]!.length
export const height = map.rows.length

/** What is on a tile, or nothing outside of the map. */
export function character(x: number, y: number): string {
  return map.rows[y]?.[x] ?? ''
}

/** Whether an avatar can stand on a tile. Other avatars never matter (MAP-3). */
export function isFree(x: number, y: number): boolean {
  return ['.', 'E'].includes(character(x, y))
}

/** The tiles that people can sit on, and which way they look there. */
const seats: Record<string, Facing> = {
  '^': 'up',
  v: 'down',
  '<': 'left',
  '>': 'right',
  u: 'up',
  d: 'down',
  l: 'left',
  r: 'right',
}

/**
 * Which way people look who sit on a tile, if it is a chair or a part of a sofa
 * (MAP-7). Whoever is on such a tile is sitting.
 */
export function seatFacing({ x, y }: Tile): Facing | undefined {
  return seats[character(x, y)]
}

function areaAt({ x, y }: Tile) {
  return map.areas.find(
    (area) =>
      x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height,
  )
}

/** The name of the area that a tile is in. Doorways belong to the lounge floor. */
export function areaName(tile: Tile): string {
  return areaAt(tile)?.name ?? 'Lounge floor'
}

/** Whether a tile is outside of all rooms, where people can fight (PVP-1). */
export function isLoungeFloor(tile: Tile): boolean {
  return !areaAt(tile)
}

/** Whether a tile is in the room where people can beat dummies (TRN-1). */
export function isTrainingRoom(tile: Tile): boolean {
  return areaAt(tile)?.kind === 'training_room'
}

/** Whether a dummy stands on a tile. It blocks the way. */
export function isDummy(x: number, y: number): boolean {
  return character(x, y) === 'X'
}

/** Where all the dummies stand. */
export const dummies: Tile[] = map.rows.flatMap((row, y) =>
  [...row].flatMap((_, x) => (isDummy(x, y) ? [{ x, y }] : [])),
)

/** The name of the meeting room that a tile is in. */
export function meetingRoom(tile: Tile): string | undefined {
  const area = areaAt(tile)
  return area?.kind === 'meeting_room' ? area.name : undefined
}

/** The tile that leads into a meeting room, which is the only way in. */
export interface Doorway extends Tile {
  /** The name of the room. */
  room: string
  /** The tile behind the door. */
  inside: Tile
}

export const doorways: Doorway[] = map.rows.flatMap((row, y) =>
  [...row].flatMap((_, x) => {
    if (!isFree(x, y) || areaAt({ x, y })) return []
    const sides = Object.values(directions).map((side) => ({ x: x + side.x, y: y + side.y }))
    const inside = sides.find(meetingRoom)
    return inside ? [{ x, y, room: meetingRoom(inside)!, inside }] : []
  }),
)

/** The doorway that a tile is, if it is one. */
export function doorwayAt({ x, y }: Tile): Doorway | undefined {
  return doorways.find((doorway) => doorway.x === x && doorway.y === y)
}

/**
 * Whether an avatar can walk to a tile next to it. This is not about sitting down, so
 * no way leads across a seat.
 */
export function canStep(from: Tile, x: number, y: number): boolean {
  if (!isFree(from.x + x, from.y + y)) return false
  // Diagonal steps cannot cut corners. For the others, the sides are the tile where the
  // avatar is, and that can be a seat.
  return !x || !y || (isFree(from.x + x, from.y) && isFree(from.x, from.y + y))
}

/** The steps to every tile around, straight ones first. */
const steps = [
  ...Object.values(directions),
  ...[-1, 1].flatMap((x) => [-1, 1].map((y) => ({ x, y }))),
]

// Whole numbers, close enough to 1 and the square root of 2.
const STRAIGHT_COST = 5
const DIAGONAL_COST = 7

/**
 * The shortest way to a tile, without the tile where it starts. If nobody can get
 * there, it leads to the nearest tile that can be reached.
 */
export function findPath(from: Tile, to: Tile): Tile[] {
  const index = (tile: Tile) => tile.y * width + tile.x
  const costs = new Map([[index(from), 0]])
  const previous = new Map<number, Tile>()
  /** The tiles to continue from, by what it costs to get there. */
  const open: Tile[][] = [[from]]
  let best = from
  let bestDistance = Infinity

  for (let cost = 0; cost < open.length; cost++) {
    for (const tile of open[cost] ?? []) {
      // There was a shorter way.
      if (costs.get(index(tile)) !== cost) continue
      const distance = Math.hypot(tile.x - to.x, tile.y - to.y)
      if (distance < bestDistance) {
        best = tile
        bestDistance = distance
      }
      if (distance === 0) break
      for (const { x, y } of steps) {
        if (!canStep(tile, x, y)) continue
        const next = { x: tile.x + x, y: tile.y + y }
        const nextCost = cost + (x && y ? DIAGONAL_COST : STRAIGHT_COST)
        if (nextCost >= (costs.get(index(next)) ?? Infinity)) continue
        costs.set(index(next), nextCost)
        previous.set(index(next), tile)
        ;(open[nextCost] ??= []).push(next)
      }
    }
    if (bestDistance === 0) break
  }

  const path: Tile[] = []
  for (let tile = best; tile !== from; tile = previous.get(index(tile))!) path.unshift(tile)
  return path
}

/**
 * The shortest way to someone, without the tile where it starts. It ends beside them,
 * or the avatars would cover each other. Only if that is in another area, such as in the
 * doorway of their room, it goes all the way: people in different areas are never
 * connected (VOC-1).
 */
export function findPathTo(from: Tile, person: Tile): Tile[] {
  // Nobody can walk across a seat, so the way to someone who sits ends beside them.
  const path = findPath(from, person)
  const end = path.at(-1)
  const beside = path.at(-2) ?? from
  if (end?.x === person.x && end.y === person.y && areaName(beside) === areaName(person)) path.pop()
  return path
}
