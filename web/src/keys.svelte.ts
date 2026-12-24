import { emotes, type Emote } from './emotes'
import { arrowKeys, keyLabel } from './keys'
import type { Facing } from './map'

/** What the user can do with a key (SET-2). */
export type Action =
  | `walk_${Facing}_key`
  | `${Emote}_key`
  | 'attack_key'
  | 'interact_key'
  | 'chat_key'
  | 'mute_key'
  | 'push_to_talk_key'

/** The name of the key for each action, see `keyName`. The service has them in `src/models.rs`. */
export type Keys = Record<Action, string>

const STANDARD: Keys = {
  walk_up_key: 'W',
  walk_left_key: 'A',
  walk_down_key: 'S',
  walk_right_key: 'D',
  attack_key: 'F',
  interact_key: 'E',
  wave_key: '1',
  clap_key: '2',
  laugh_key: '3',
  dance_key: '4',
  cheer_key: '5',
  cry_key: '6',
  chat_key: 'T',
  mute_key: 'M',
  push_to_talk_key: 'V',
}

/** What the user calls each action, in the order in which they see them. */
export const jobs: Record<Action, string> = {
  walk_up_key: 'Walk up',
  walk_left_key: 'Walk left',
  walk_down_key: 'Walk down',
  walk_right_key: 'Walk right',
  attack_key: 'Attack',
  interact_key: 'Interact (sit, knock, play with a pet)',
  wave_key: 'Wave',
  clap_key: 'Clap',
  laugh_key: 'Laugh',
  dance_key: 'Dance',
  cheer_key: 'Cheer',
  cry_key: 'Cry',
  chat_key: 'Open chat',
  mute_key: 'Mute or unmute',
  push_to_talk_key: 'Push to talk',
}

export const actions = Object.keys(jobs) as Action[]

/** What the keys do now. Everything that a key can do asks this. */
class AppKeys {
  /** Change it with {@link use}. */
  current = $state.raw(STANDARD)
  /** Where each key walks to, by its name. */
  walk: Record<string, Facing> = $derived({
    ...arrowKeys,
    [this.current.walk_up_key]: 'up',
    [this.current.walk_left_key]: 'left',
    [this.current.walk_down_key]: 'down',
    [this.current.walk_right_key]: 'right',
  })
  /** The emote for each key, by its name. */
  emotes: Record<string, Emote> = $derived(
    Object.fromEntries(emotes.map((emote) => [this.current[`${emote}_key`], emote])),
  )

  /** Changes them at once. The account keeps them, and the service tells them at every visit. */
  use(keys: Keys) {
    this.current = keys
  }

  /** Goes back to what they are for someone who has not changed them. */
  reset() {
    this.current = STANDARD
  }

  /** What the user calls the key for something, for example `V` or `Shift Left`. */
  label(action: Action): string {
    return keyLabel(this.current[action])
  }

  /** What a key does already, if anything. It cannot do something else then (SET-4). */
  actionOf(name: string): Action | undefined {
    const facing = arrowKeys[name]
    if (facing) return `walk_${facing}_key`
    return actions.find((action) => this.current[action] === name)
  }
}

export const appKeys = new AppKeys()
