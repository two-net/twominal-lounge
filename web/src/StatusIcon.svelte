<script lang="ts">
  import { appear } from './motion.svelte'
  import { statuses, type PersonStatus } from './status'

  /** The icon of a status. The label has to be next to it. */
  let { status }: { status: PersonStatus } = $props()
</script>

<svg viewBox="-1.3 -1.3 2.6 2.6" aria-hidden="true">
  {#key status}
    <path d={statuses[status].icon} fill={statuses[status].color} in:appear />
  {/key}
</svg>

<style>
  svg {
    width: 1em;
    height: 1em;
    flex: none;
  }

  /* The colors are light, and would be hard to see on a white page. */
  path {
    stroke: light-dark(#2e2636, transparent);
    stroke-width: 0.2;
  }
</style>
