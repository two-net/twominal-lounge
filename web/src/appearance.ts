/** How a user appears to everyone in the lounge. See `src/models.rs`. */
export interface Appearance {
  look: Look
  /** The pet that is out, if there is one. */
  pet: NamedPet | null
}

export interface NamedPet {
  kind: PetKind
  /** Empty until the owner gives it one. */
  name: string | null
}

export interface Look {
  skin: Skin
  hair: Hair
  hair_color: HairColor
  outfit: Outfit
  outfit_color: OutfitColor
}

// The keys below are the names that the service knows and stores. It refuses
// others, so change both together.

export const skins = {
  porcelain: { label: 'Porcelain', color: '#fbdfd0' },
  fair: { label: 'Fair', color: '#f3c5a5' },
  tan: { label: 'Tan', color: '#dfa277' },
  olive: { label: 'Olive', color: '#bd8a5a' },
  brown: { label: 'Brown', color: '#93603c' },
  deep: { label: 'Deep', color: '#70462f' },
}

export const hairs = {
  none: { label: 'None' },
  short: { label: 'Short' },
  spiky: { label: 'Spiky' },
  curly: { label: 'Curly' },
  bob: { label: 'Bob' },
  long: { label: 'Long' },
  ponytail: { label: 'Ponytail' },
  bun: { label: 'Bun' },
}

export const hairColors = {
  black: { label: 'Black', color: '#443d52' },
  brown: { label: 'Brown', color: '#7b4b32' },
  auburn: { label: 'Auburn', color: '#b4492f' },
  blond: { label: 'Blond', color: '#f0c662' },
  gray: { label: 'Gray', color: '#b9bcc9' },
  pink: { label: 'Pink', color: '#f58fb5' },
  blue: { label: 'Blue', color: '#5b8df0' },
  green: { label: 'Green', color: '#58b482' },
}

export const outfits = {
  t_shirt: { label: 'T-shirt' },
  hoodie: { label: 'Hoodie' },
  jacket: { label: 'Jacket' },
  suit: { label: 'Suit' },
  dress: { label: 'Dress' },
  overalls: { label: 'Overalls' },
}

export const outfitColors = {
  red: { label: 'Red', color: '#e0524d' },
  orange: { label: 'Orange', color: '#f0893e' },
  yellow: { label: 'Yellow', color: '#f5c93f' },
  green: { label: 'Green', color: '#4da56b' },
  blue: { label: 'Blue', color: '#4b7fe0' },
  purple: { label: 'Purple', color: '#8f63d2' },
  white: { label: 'White', color: '#f5f3ee' },
  black: { label: 'Black', color: '#4a4658' },
}

export const pets = {
  cat: { label: 'Cat' },
  dog: { label: 'Dog' },
  rabbit: { label: 'Rabbit' },
  fox: { label: 'Fox' },
  hedgehog: { label: 'Hedgehog' },
  duck: { label: 'Duck' },
}

/** The most characters in the name of a pet. The service checks this too. */
export const MAX_PET_NAME = 20

export type Skin = keyof typeof skins
export type Hair = keyof typeof hairs
export type HairColor = keyof typeof hairColors
export type Outfit = keyof typeof outfits
export type OutfitColor = keyof typeof outfitColors
export type PetKind = keyof typeof pets

/** The names of the choices, in the order to show them. */
export function names<Name extends string>(choices: Record<Name, unknown>): Name[] {
  return Object.keys(choices) as Name[]
}

/** The look that a new user starts with, and keeps if they skip the step. */
export function randomLook(): Look {
  return {
    skin: anyOf(skins),
    hair: anyOf(hairs),
    hair_color: anyOf(hairColors),
    outfit: anyOf(outfits),
    outfit_color: anyOf(outfitColors),
  }
}

function anyOf<Name extends string>(choices: Record<Name, unknown>): Name {
  const all = names(choices)
  return all[Math.floor(Math.random() * all.length)]!
}
