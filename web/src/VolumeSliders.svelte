<script lang="ts">
  import { effects } from './effects'
  import { post } from './post'
  import { Saver } from './saver.svelte'
  import { appVolumes, type Volumes } from './volumes.svelte'

  /** Changes how loud voices and the sounds of the app are (SET-1). */

  const id = $props.id()

  const saver = new Saver<Volumes>({
    current: () => appVolumes.current,
    use: (volumes) => appVolumes.use(volumes),
    send: (volumes) => post('/volumes', volumes),
  })
</script>

<!-- It applies while the user still moves it, and is saved when they let go. -->
{#snippet slider(name: keyof Volumes, label: string, hint: string, onchange: () => void)}
  <div class="volume">
    <label for="{id}-{name}">{label}</label>
    <div class="line">
      <input
        id="{id}-{name}"
        type="range"
        min="0"
        max="100"
        step="5"
        aria-valuetext="{appVolumes.current[name]}%"
        aria-describedby="{id}-{name}-hint"
        bind:value={
          () => appVolumes.current[name],
          (percent) => appVolumes.use({ ...appVolumes.current, [name]: percent })
        }
        {onchange}
      />
      <span class="percent" aria-hidden="true">{appVolumes.current[name]}%</span>
    </div>
    <p id="{id}-{name}-hint" class="hint">{hint}</p>
  </div>
{/snippet}

<div class="volumes">
  {@render slider(
    'voice',
    'Voice volume',
    'For everyone you hear. You can also turn down one person in the people list.',
    () => saver.save(),
  )}
  {@render slider(
    'effects',
    'Effects volume',
    'For your own fights and level-ups, and for knocks on the meeting room you are in.',
    () => {
      saver.save()
      effects.play('hit')
    },
  )}
  <p role="status">{saver.problem}</p>
</div>

<style>
  /* Like the tests of the devices above */
  .volumes {
    display: grid;
    gap: 0.5rem;
    max-width: 26rem;
    margin: 1.5rem auto;
    text-align: start;
  }

  .volume {
    display: grid;
    gap: 0.5rem;
  }

  .volume + .volume {
    margin-top: 1rem;
  }

  label {
    font-weight: bold;
  }

  .line {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  input {
    flex: 1;
    min-width: 0;
    margin: 0;
  }

  /* As wide as the longest one, so that the slider does not move under the pointer. */
  .percent {
    min-width: 3em;
    font-variant-numeric: tabular-nums;
    text-align: end;
  }

  p {
    margin: 0;
  }

  .hint {
    font-size: 0.875rem;
  }

  [role='status'] {
    font-weight: bold;
  }
</style>
