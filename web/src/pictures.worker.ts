/**
 * Makes a track from the pictures that the desktop app takes on a Mac. See `screen.ts`, which gets
 * the track first and then sends the pictures. WebKit can only do this in a worker.
 */

/** TypeScript does not know this yet. */
declare class VideoTrackGenerator {
  readonly track: MediaStreamTrack
  readonly writable: WritableStream<VideoFrame>
}

/** How the desktop app writes colors. Without this, they would be a little off. */
const colorSpace: VideoColorSpaceInit = {
  matrix: 'bt709',
  primaries: 'bt709',
  transfer: 'iec61966-2-1',
  fullRange: false,
}

const generator = new VideoTrackGenerator()
const writer = generator.writable.getWriter()
let last: VideoFrame | undefined

/** `desktop/src/capture.rs` says what is in there. */
onmessage = ({ data }: MessageEvent<ArrayBuffer>) => {
  // In microseconds
  const timestamp = Math.round(performance.now() * 1000)
  const [codedWidth, codedHeight] = new Uint32Array(data, 0, 2) as unknown as [number, number]
  if (codedWidth) {
    last?.close()
    const pixels = new Uint8Array(data, 8)
    const format = 'NV12'
    last = new VideoFrame(pixels, { format, codedWidth, codedHeight, timestamp, colorSpace })
  }
  // The same one again if nothing has changed, for those who have just come to the share. It only
  // fails if the track has ended.
  if (last) writer.write(new VideoFrame(last, { timestamp })).catch(() => {})
}

postMessage(generator.track, { transfer: [generator.track as unknown as Transferable] })
