import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { connect, type AddressInfo, type Socket } from 'node:net'
import { createServer } from 'node:tls'

/**
 * Gives a lounge on this computer an https address too, as the hosting does for the real one. No
 * browser trusts the certificate by itself.
 */
export async function encrypt(lounge: string): Promise<{ address: string; close: () => void }> {
  const { hostname, port } = new URL(lounge)
  // The key comes first, and then the certificate.
  const pem = execFileSync(
    'openssl',
    'req -x509 -newkey rsa:2048 -nodes -subj /CN=localhost -days 7 -keyout /dev/stdout'.split(' '),
    { stdio: ['ignore', 'pipe', 'ignore'] },
  )
  const sockets = new Set<Socket>()
  const server = createServer({ key: pem, cert: pem }, (browser) => {
    const service = connect(Number(port), hostname)
    for (const [from, to] of [
      [browser, service],
      [service, browser],
    ] as const) {
      sockets.add(from)
      from.pipe(to)
      // It only fails if one of the two has hung up, and then the other one has to as well.
      from.on('error', () => {})
      from.on('close', () => {
        sockets.delete(from)
        to.destroy()
      })
    }
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return {
    address: `https://127.0.0.1:${(server.address() as AddressInfo).port}`,
    close: () => {
      server.close()
      for (const socket of sockets) socket.destroy()
    },
  }
}
