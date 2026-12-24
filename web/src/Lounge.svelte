<script lang="ts">
  import CameraTiles from './CameraTiles.svelte'
  import ChangeAppearance from './ChangeAppearance.svelte'
  import ChatPanel from './ChatPanel.svelte'
  import DeleteAccount from './DeleteAccount.svelte'
  import { emotes } from './emotes'
  import { drawLock, margin } from './furniture'
  import { ATTACK_KEY, CHAT_KEY, emoteKeys, INTERACT_KEY, walkKeys } from './keys'
  import { live, type Person } from './live.svelte'
  import { character, doorways, height, isDummy, isFree, map, width } from './map'
  import MeetingRoom from './MeetingRoom.svelte'
  import PeopleList from './PeopleList.svelte'
  import { post } from './post'
  import Settings from './Settings.svelte'
  import ShareNotice from './ShareNotice.svelte'
  import ShareStage from './ShareStage.svelte'
  import { drawSpeaking } from './speaking'
  import { drawHealth, Sprites, type Stride } from './sprites'
  import { statuses } from './status'
  import StatusIcon from './StatusIcon.svelte'
  import { drawLevelUp, fade, rise } from './training'
  import VoicePanel from './VoicePanel.svelte'
  import type { Me, Other } from './walking'

  /** The map with everyone on it, and what the user can do there. */
  let { ondeleted }: { ondeleted: () => void } = $props()

  /** The size of a tile on the page, more or less. */
  const TILE = 48

  const numbers = new Intl.NumberFormat('en')

  const emoteHint = emotes.map((emote, index) => `${index + 1} ${emote}`).join(', ')

  const floors = {
    lounge_floor: ['#ecdcc3', '#e6d4b8'],
    meeting_room: ['#cfdaea', '#c7d3e5'],
    training_room: ['#d3e3cc', '#cadcc2'],
  } as const

  /** One step with each leg, and a moment with both feet on the ground in between. */
  const gait: Stride[] = [1, 0, -1, 0]

  const { chat } = live

  /** Why something did not work. */
  let problem = $state('')
  /** This wins over every other status, so it always shows (STA-1). */
  let doNotDisturb = $derived(live.me?.status === 'do_not_disturb')
  let isChangingStatus = false
  /** What the user is doing in a dialog. */
  let doing = $state<'change_avatar' | 'change_pet' | 'settings' | 'delete_account'>()
  /** There is only room for one of them beside the map, and the chat wins. */
  let wantsList = $state(false)
  let isListOpen = $derived(wantsList && !chat.isOpen)
  /** What has become of the walk to someone. */
  let walkNews = $state('')
  let chatPanel = $state<ChatPanel>()
  let mapElement: HTMLElement
  let listButton: HTMLElement
  let chatButton: HTMLElement
  /** The top left corner of what is on the screen, in tiles. */
  let camera = { x: 0, y: 0 }
  /** The exact size of a tile on the page. */
  let tileSize = TILE

  /** The live connection notices when it worked. */
  async function signOut() {
    problem = ''
    const failed = 'You are still signed in, because the lounge did not answer. Try again.'
    try {
      const response = await fetch('/sign-out', { method: 'POST' })
      if (!response.ok) problem = failed
    } catch {
      problem = failed
    }
  }

  /** The service then shows the change to everyone, and to this app too. */
  async function toggleDoNotDisturb() {
    if (isChangingStatus) return
    isChangingStatus = true
    problem = ''
    const result = await post('/do-not-disturb', { is_on: !doNotDisturb })
    problem = result.problem
    isChangingStatus = false
  }

  /** The keys only work while the map has the focus (SET-3). */
  function closeDialog() {
    doing = undefined
    mapElement.focus()
  }

  function toggleList() {
    wantsList = !isListOpen
    chat.close()
  }

  function closeList() {
    wantsList = false
    listButton.focus()
  }

  function toggleChat() {
    if (chat.isOpen) return chat.close()
    openChat()
  }

  function openChat() {
    wantsList = false
    chat.open()
  }

  function closeChat() {
    chat.close()
    chatButton.focus()
  }

  function writeTo(username: string) {
    wantsList = false
    chat.openDirect(username)
  }

  /** The focus goes back to the map, so that the keys work on the way and after it. */
  function walkToPerson(username: string) {
    live.walkToPerson(username, (how) => {
      walkNews = {
        arrived: `You have reached ${username}.`,
        left: `${username} has left the lounge.`,
        blocked: `${username} is in a room that you cannot enter now.`,
        stopped: '',
      }[how]
    })
    walkNews = `Walking to ${username}…`
    mapElement.focus()
  }

  function press(event: KeyboardEvent) {
    // These belong to the browser. On a Mac, the keys that are down would never be
    // reported as up.
    if (event.ctrlKey || event.metaKey || event.altKey) return live.walker?.releaseAll()
    const direction = walkKeys[event.code]
    const emote = emoteKeys[event.code]
    const isInteract = event.code === INTERACT_KEY
    const isChat = event.code === CHAT_KEY
    const isAttack = event.code === ATTACK_KEY
    if (!direction && !emote && !isInteract && !isChat && !isAttack) return
    event.preventDefault()
    if (event.repeat) return
    if (direction) {
      walkNews = ''
      live.walker?.press(direction)
    }
    if (emote) live.walker?.react(emote)
    if (isAttack) live.walker?.attack()
    if (isInteract) {
      if (live.canKnock) live.knock()
      else live.walker?.interact()
    }
    if (isChat) {
      openChat()
      // It may have been open already.
      chatPanel?.focus()
    }
  }

  function release(event: KeyboardEvent) {
    const direction = walkKeys[event.code]
    if (direction) live.walker?.release(direction)
    if (event.code === ATTACK_KEY) live.walker?.stopAttacking()
  }

  function click(event: PointerEvent) {
    if (event.button !== 0) return
    walkNews = ''
    live.walker?.walkTo({
      x: Math.floor(camera.x + event.offsetX / tileSize),
      y: Math.floor(camera.y + event.offsetY / tileSize),
    })
  }

  /** Draws the map for as long as it is on the page. */
  function start(canvas: HTMLCanvasElement) {
    const context = canvas.getContext('2d', { alpha: false })!
    let sprites: Sprites | undefined
    let last = performance.now()
    let request = requestAnimationFrame(function frame(now) {
      request = requestAnimationFrame(frame)
      const passed = Math.max(0, now - last)
      last = now
      live.walker?.advance(passed)
      for (const other of live.others.values()) other.advance(passed)
      for (const dummy of live.dummies) dummy.advance(passed)
      live.voice.updateVolumes()
      live.voice.updateSpeaking(now)

      // Whole pixels, or there would be gaps between the tiles. This changes with the
      // zoom of the browser, or on another screen.
      const tile = Math.round(TILE * devicePixelRatio)
      if (sprites?.tile !== tile) sprites = new Sprites(tile)
      tileSize = tile / devicePixelRatio
      const pixelWidth = Math.round(canvas.clientWidth * devicePixelRatio)
      const pixelHeight = Math.round(canvas.clientHeight * devicePixelRatio)
      if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
        canvas.width = pixelWidth
        canvas.height = pixelHeight
      }
      if (live.walker) draw(context, sprites, live.walker, now)
    })
    return () => cancelAnimationFrame(request)
  }

  function draw(context: CanvasRenderingContext2D, sprites: Sprites, me: Me, now: number) {
    const { tile } = sprites
    const [across, down] = [context.canvas.width / tile, context.canvas.height / tile]
    camera = { x: follow(me.x + 0.5, across, width), y: follow(me.y + 0.5, down, height) }
    /** Whole pixels, or everything would be blurred. */
    const place = (x: number, y: number) =>
      [Math.round((x - camera.x) * tile), Math.round((y - camera.y) * tile)] as const

    const [left, top] = [Math.floor(camera.x), Math.floor(camera.y)]
    const [right, bottom] = [Math.ceil(camera.x + across), Math.ceil(camera.y + down)]
    context.fillStyle = '#2b2738'
    context.fillRect(0, 0, context.canvas.width, context.canvas.height)
    drawFloors(context, place, [left, top, right, bottom])

    const goal = me.goal
    if (goal) {
      const [x, y] = place(goal.x + 0.5, goal.y + 0.5)
      context.strokeStyle = 'rgb(46 38 54 / 0.55)'
      context.lineWidth = tile * 0.06
      context.beginPath()
      context.ellipse(x, y, tile * 0.32, tile * 0.24, 0, 0, 2 * Math.PI)
      context.stroke()
    }

    const visible: { person: Person; walker: Me | Other }[] = []
    for (const person of live.people) {
      const walker = person.username === live.username ? me : live.others.get(person.username)
      if (!walker) continue
      const { x, y } = walker
      // The label is wider than the avatar and stands above it, and a bubble above that.
      if (x < left - 3 || x > right + 3 || y < top - 1 || y > bottom + 4) continue
      visible.push({ person, walker })
    }
    // Whoever is further down is in front. Names keep the order from changing.
    visible.sort(
      (a, b) => a.walker.y - b.walker.y || (a.person.username < b.person.username ? -1 : 1),
    )

    let next = 0
    for (let y = top; y <= bottom + 1; y++) {
      // Whoever is on this row or on the way to it stands behind what is on the next.
      for (let x = left - 1; x <= right; x++) {
        if (!character(x, y) || isFree(x, y)) continue
        if (isDummy(x, y)) {
          sprites.drawDummy(context, live.dummyAt({ x, y })!.pose(now), ...place(x, y))
          continue
        }
        context.drawImage(sprites.furniture(x, y), ...place(x - margin.side, y - margin.top))
      }
      for (const { x, y: outside, room, inside } of doorways) {
        if (Math.max(outside, inside.y) !== y || !live.doors.has(room)) continue
        context.drawImage(sprites.door(), ...place(x - margin.side, y - margin.top))
      }
      for (; next < visible.length && visible[next]!.walker.y < y + 0.5; next++) {
        const { person, walker } = visible[next]!
        const { facing, isSitting, emote, emoteMs } = walker
        const isWalking = walker.isWalking && !isSitting
        const stride = isWalking ? gait[Math.floor(walker.distance * 2.5) % gait.length]! : 0
        // Everyone breathes at a moment of their own.
        const breath = isWalking ? 1 : 1 + 0.015 * Math.sin(now / 450 + phase(person.username))
        const [avatarX, avatarY] = place(walker.x + 0.5, walker.y + 0.8)
        const fight = walker.moves.animate()
        const action = { facing, stride, isSitting, emote, emoteMs, fight }
        const newLevel = walker.newLevel.now
        if (newLevel) drawLevelUp(context, avatarX, avatarY, tile, newLevel.part)
        sprites.drawAvatar(context, person.look, action, avatarX, avatarY, breath)
        if (!isSitting) continue
        const front = sprites.furniture(walker.x, walker.y, true)
        context.drawImage(front, ...place(walker.x - margin.side, walker.y - margin.top))
      }
    }

    /** What is above the labels, or the label of someone else could hide it. */
    const above: (() => void)[] = []
    for (const { tile: spot, health } of live.dummies) {
      if (!health || health === 1) continue
      const [x, y] = place(spot.x + 0.5, spot.y - 0.86)
      const size = [tile * 1.1, Math.round(tile * 0.18)] as const
      above.push(() => drawHealth(context, x, y, size, health))
    }
    for (const { person, walker } of visible) {
      const isProtected = live.isProtected(person, walker)
      const label = sprites.label(person.username, person.level, person.status, isProtected)
      const [x, feet] = place(walker.x + 0.5, walker.y - 0.8)
      let y = feet - label.height
      context.drawImage(label, Math.round(x - label.width / 2), y)
      y -= Math.round(tile * 0.06)
      const { health } = walker.fighter
      if (health < 1) {
        const size = [tile * 1.3, Math.round(tile * 0.18)] as const
        const barY = (y -= size[1])
        above.push(() => drawHealth(context, x, barY, size, health))
        y -= Math.round(tile * 0.06)
      }
      const text = chat.bubble(person.username, now)
      if (text) {
        const bubble = sprites.bubble(text)
        const bubbleY = (y -= bubble.height)
        above.push(() => context.drawImage(bubble, Math.round(x - bubble.width / 2), bubbleY))
        y -= Math.round(tile * 0.06)
      }
      if (live.voice.speaking.has(person.username)) {
        const markerY = y
        above.push(() => drawSpeaking(context, x, markerY, tile * 0.32, now))
        y -= Math.round(tile * 0.5)
      }
      const gained = walker === me ? me.gained.now : undefined
      if (gained) y = cheer(`+${gained.value} EXP`, 1, gained.part, x, y)
      const newLevel = walker.newLevel.now
      if (newLevel) cheer(`Level ${newLevel.value}!`, 1.4, newLevel.part, x, y)
    }
    for (const drawAbove of above) drawAbove()

    /** Lets a few words rise from `y`, and returns where there is room above them. */
    function cheer(text: string, scale: number, part: number, x: number, y: number): number {
      const words = sprites.cheer(text, scale)
      const top = y - words.height
      above.push(() => {
        context.globalAlpha = fade(part)
        const height = Math.round(top - rise(part) * tile * 0.35)
        context.drawImage(words, Math.round(x - words.width / 2), height)
        context.globalAlpha = 1
      })
      return top - Math.round(tile * 0.1)
    }
  }

  function drawFloors(
    context: CanvasRenderingContext2D,
    place: (x: number, y: number) => readonly [number, number],
    [left, top, right, bottom]: [number, number, number, number],
  ) {
    const areas = [{ kind: 'lounge_floor', name: '', x: 0, y: 0, width, height }, ...map.areas]
    for (const area of areas) {
      const [light, dark] = floors[area.kind as keyof typeof floors]
      const [x1, y1] = [Math.max(left, area.x), Math.max(top, area.y)]
      const [x2, y2] = [
        Math.min(right, area.x + area.width),
        Math.min(bottom, area.y + area.height),
      ]
      if (x1 >= x2 || y1 >= y2) continue
      const [startX, startY] = place(x1, y1)
      const [endX, endY] = place(x2, y2)
      context.fillStyle = light
      context.fillRect(startX, startY, endX - startX, endY - startY)
      context.fillStyle = dark
      for (let y = y1; y < y2; y++) {
        for (let x = x1 + ((x1 + y) % 2); x < x2; x += 2) {
          const [tileX, tileY] = place(x, y)
          const [nextX, nextY] = place(x + 1, y + 1)
          context.fillRect(tileX, tileY, nextX - tileX, nextY - tileY)
        }
      }
      // On the row that is always free of furniture
      const [x, y] = place(area.x + area.width / 2, area.y + 0.55)
      context.fillStyle = 'rgb(46 38 54 / 0.45)'
      context.font = `600 ${(endX - startX) / (x2 - x1) / 3}px system-ui, sans-serif`
      context.textAlign = 'center'
      context.textBaseline = 'middle'
      context.fillText(area.name, x, y)
      if (!live.doors.has(area.name)) continue
      const size = (endX - startX) / (x2 - x1) / 7
      context.save()
      context.translate(x - context.measureText(area.name).width / 2 - 2 * size, y - size * 0.2)
      context.scale(size, size)
      drawLock(context, context.fillStyle)
      context.restore()
    }
  }

  /** Keeps a point in the middle of the screen, but does not go past the edge of the map. */
  function follow(center: number, visible: number, size: number) {
    if (visible >= size) return (size - visible) / 2
    return Math.min(Math.max(center - visible / 2, 0), size - visible)
  }

  function phase(username: string) {
    let sum = 0
    for (const letter of username) sum = (sum * 31 + letter.charCodeAt(0)) % 628
    return sum / 100
  }
</script>

<main>
  <h1 class="for-screen-readers">Twominal Lounge</h1>
  <ShareNotice />
  <div class={['row', { shares: live.voice.largeShare }]}>
    <div class="view">
      <ShareStage />
      <div class="ground">
        <!-- An application handles keys and clicks by itself, but Svelte does not know that. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div
          class="map"
          tabindex="0"
          role="application"
          aria-label="Map of the lounge. Walk with the arrow keys or W, A, S and D. Press E beside a chair or sofa to sit, and at a locked door to knock. Press T to chat. Press F to attack someone in front of you, just for fun, or a dummy in the training room to earn EXP. Emotes: {emoteHint}."
          onkeydown={press}
          onkeyup={release}
          onblur={() => live.walker?.releaseAll()}
          onpointerdown={click}
          {@attach (element) => {
            mapElement = element
            mapElement.focus()
          }}
        >
          <canvas {@attach start}></canvas>
        </div>
        <CameraTiles />
      </div>
    </div>

    {#if chat.isOpen}
      <ChatPanel
        bind:this={chatPanel}
        id="chat"
        onleave={() => mapElement.focus()}
        onclose={closeChat}
      />
    {:else if isListOpen}
      <PeopleList id="people" onwalk={walkToPerson} onmessage={writeTo} onclose={closeList} />
    {/if}
  </div>

  <div class="panel">
    <p class="user" role="status">
      Signed in as {live.username}
      {#if live.me}
        <span><StatusIcon status={live.me.status} /> {statuses[live.me.status].label}</span>
      {/if}
    </p>
    {#if live.progress}
      <p class="exp">
        Level {live.progress.level}
        {#if live.progress.needed}
          <progress
            max={live.progress.needed}
            value={live.progress.exp}
            aria-label="Progress to level {live.progress.level + 1}"
          ></progress>
          {numbers.format(live.progress.exp)} of {numbers.format(live.progress.needed)} EXP
        {:else}
          (the highest one)
        {/if}
      </p>
    {/if}
    <p>
      Walk with the arrow keys or W, A, S and D, or click a spot on the map. Press E beside a chair
      or sofa to sit, and at a locked door to knock. Press T to chat.
    </p>
    <p>
      Press F to attack someone in front of you, just for fun. A shield marks those who are out of
      all fights. Beat the dummies in the training room to earn EXP. Each level makes you stronger.
    </p>
    <p>Emotes: {emoteHint}</p>
    <p role="status">{walkNews}</p>
    <VoicePanel />
    <MeetingRoom focusMap={() => mapElement.focus()} />
    <div class="buttons">
      <button
        aria-expanded={isListOpen}
        aria-controls={isListOpen ? 'people' : undefined}
        onclick={toggleList}
        {@attach (element) => {
          listButton = element
        }}
      >
        People ({live.people.length})
      </button>
      <button
        aria-expanded={chat.isOpen}
        aria-controls={chat.isOpen ? 'chat' : undefined}
        onclick={toggleChat}
        {@attach (element) => {
          chatButton = element
        }}
      >
        Chat{#if chat.unread}<strong>{` (${chat.unread} unread)`}</strong>{/if}
      </button>
      <button class="toggle" aria-pressed={doNotDisturb} onclick={toggleDoNotDisturb}>
        Do not disturb
      </button>
      <button onclick={() => (doing = 'change_avatar')}>Change avatar</button>
      <button onclick={() => (doing = 'change_pet')}>Change pet</button>
      <button onclick={() => (doing = 'settings')}>Settings</button>
      <button onclick={signOut}>Sign out</button>
      <button onclick={() => (doing = 'delete_account')}>Delete account</button>
    </div>
    <p role="alert">{problem}</p>
    <p class="for-screen-readers" role="status">{chat.news}</p>
    <p class="for-screen-readers" role="status">
      {live.newLevel ? `You have reached level ${live.newLevel}.` : ''}
    </p>
  </div>

  {#if doing === 'delete_account'}
    <DeleteAccount {ondeleted} onclose={closeDialog} />
  {:else if doing === 'settings'}
    <Settings onclose={closeDialog} />
  {:else if doing && live.me}
    <ChangeAppearance
      part={doing === 'change_avatar' ? 'avatar' : 'pet'}
      current={live.me}
      onclose={closeDialog}
    />
  {/if}
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    position: fixed;
    inset: 0;
    /* Only in a window that is too small for the map and everything below it */
    overflow-y: auto;
  }

  .row {
    display: flex;
    flex: 1 0 15rem;
    min-height: 0;
  }

  /* Enough for a share above the map */
  .shares {
    flex-basis: 32rem;
  }

  .view {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
  }

  /* Where the user can walk, also while they look at a share */
  .ground {
    position: relative;
    flex: 1;
  }

  /* Still enough to see who is near, and to walk away */
  .shares .ground {
    flex: 0 0 max(9rem, 25%);
  }

  .map {
    position: absolute;
    inset: 0;
  }

  /* Inside, because the map goes up to the edge of the page. */
  .map:focus-visible::after {
    content: '';
    position: absolute;
    inset: 0;
    border: 3px solid Highlight;
    pointer-events: none;
  }

  .map:focus {
    outline: none;
  }

  /* The size of the page decides, not the size of the picture. */
  canvas {
    position: absolute;
    width: 100%;
    height: 100%;
  }

  .panel {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 0.5rem 1.5rem;
    padding: 0.5rem 1rem;
  }

  p {
    margin: 0;
  }

  .exp,
  .user,
  .user span {
    display: flex;
    align-items: center;
    gap: 0.375rem;
  }

  .user {
    gap: 0.75rem;
  }

  progress {
    width: 8rem;
  }

  /* The check mark shows that it is on without any color. It is inside the padding, so that
     the buttons beside it do not move. */
  .toggle {
    position: relative;
    padding-inline: 1.75rem;
  }

  .toggle[aria-pressed='true']::before {
    content: '✓' / '';
    position: absolute;
    inset-inline-start: 0.625rem;
  }

  [role='status'],
  [role='alert'] {
    font-weight: bold;
  }

  [role='alert']:empty {
    display: none;
  }
</style>
