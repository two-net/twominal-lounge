import { defineConfig } from '@playwright/test'

/** `tests/accessibility.rs` starts the service, and then runs everything here against it. */
export default defineConfig({
  timeout: 60_000,
  fullyParallel: true,
  // Each one has a lounge for itself, or people from different tests would meet.
  workers: process.env.LOUNGES!.split(' ').length,
  forbidOnly: true,
  use: {
    viewport: { width: 1280, height: 900 },
    trace: 'retain-on-failure',
  },
  projects: [
    {
      name: 'chromium',
      use: {
        browserName: 'chromium',
        launchOptions: {
          // A microphone and a camera that do not exist, and nobody has to allow them.
          args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'],
        },
      },
    },
  ],
})
