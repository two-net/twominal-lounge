/**
 * Sends a request to the service. If it did not work, `problem` says why, ready
 * to show. Otherwise it is empty, and `answer` is what the service sent, if
 * anything.
 */
export async function post(
  address: string,
  body: object,
): Promise<{ problem: string; answer?: unknown }> {
  try {
    const response = await fetch(address, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    })
    if (response.status === 200) return { problem: '', answer: await response.json() }
    if (response.ok) return { problem: '' }
    // The service explains what the user can do about it. Other errors can
    // come from the hosting in front of it, as a whole page.
    if (response.status < 500) return { problem: await response.text() }
  } catch {
    // The service did not answer.
  }
  return { problem: 'Cannot reach the lounge. Try again in a moment.' }
}
