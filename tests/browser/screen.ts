/**
 * Stands in for the screen of the user, because browsers in tests cannot share a real one. This
 * runs in the page, so it cannot use anything from outside.
 */
export function shareCanvas() {
  if (!navigator.mediaDevices) return
  navigator.mediaDevices.getDisplayMedia = async () => {
    const canvas = document.createElement('canvas')
    ;[canvas.width, canvas.height] = [1280, 720]
    const context = canvas.getContext('2d')!
    let count = 0
    setInterval(() => {
      context.fillStyle = '#f4f1ea'
      context.fillRect(0, 0, 1280, 720)
      context.fillStyle = '#333'
      context.fillRect(80, 80, 400 + (count++ % 10), 40)
    }, 100)
    return canvas.captureStream(10)
  }
}
