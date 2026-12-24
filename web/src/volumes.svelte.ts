/** How loud the app is, in percent (SET-1). See `src/models.rs`. */
export interface Volumes {
  /** Of everyone who the user hears. What they choose for one person counts on top of it. */
  voice: number
  /** Of the sounds in `effects.ts`. */
  effects: number
}

const STANDARD: Volumes = { voice: 100, effects: 50 }

/** How loud the app is now. Everything that makes a sound asks this. */
class AppVolumes {
  /** Change it with {@link use}. */
  current = $state.raw(STANDARD)

  /** Changes this at once. The account keeps it, and the service tells it at every visit. */
  use(volumes: Volumes) {
    this.current = volumes
  }

  /** Goes back to what it is for someone who has not changed it. */
  reset() {
    this.current = STANDARD
  }
}

export const appVolumes = new AppVolumes()
