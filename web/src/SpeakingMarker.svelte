<script lang="ts">
  /** Shows that someone is speaking (VOC-7). `drawSpeaking` draws the same one on the map. */
</script>

<svg viewBox="0 0 10 10" role="img" aria-label="Speaking">
  <rect x="0.8" y="3.5" width="2" height="3" rx="1" />
  <rect x="4" y="0.5" width="2" height="9" rx="1" />
  <rect x="7.2" y="3.5" width="2" height="3" rx="1" />
</svg>

<style>
  svg {
    width: 1.25em;
    height: 1.25em;
    flex: none;
    fill: #7be0a4;
  }

  /* Otherwise, only the shape says it (ANI-5). */
  @media (prefers-reduced-motion: no-preference) {
    rect {
      transform-box: fill-box;
      transform-origin: center;
      animation: speak 450ms ease-in-out infinite alternate;
    }

    rect:nth-child(2) {
      animation-name: speak-less;
      animation-duration: 350ms;
    }

    rect:nth-child(3) {
      animation-duration: 550ms;
    }
  }

  @keyframes speak {
    to {
      transform: scaleY(2.8);
    }
  }

  @keyframes speak-less {
    to {
      transform: scaleY(0.4);
    }
  }
</style>
