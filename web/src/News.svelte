<script lang="ts">
  import { live } from './live.svelte'
  import { statuses } from './status'

  /**
   * What screen readers announce wherever the user is. A dialog hides everything around it from
   * them, so each one has this too.
   */
</script>

<div class="for-screen-readers">
  <p role="status">{live.chat.news}</p>
  <p role="status">{live.me ? `Your status is: ${statuses[live.me.status].label}.` : ''}</p>
  <p role="status">{live.newLevel ? `You have reached level ${live.newLevel}.` : ''}</p>
</div>
