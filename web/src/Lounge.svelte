<script lang="ts">
  import AdminTools from './AdminTools.svelte'
  import { pets } from './appearance'
  import CameraTiles from './CameraTiles.svelte'
  import ChangeAppearance from './ChangeAppearance.svelte'
  import ChatPanel from './ChatPanel.svelte'
  import DeleteAccount from './DeleteAccount.svelte'
  import { emotes } from './emotes'
  import { keepFocus } from './focus'
  import { drawLock, margin } from './furniture'
  import { keyName } from './keys'
  import { appKeys, type Action } from './keys.svelte'
  import { live, type Person } from './live.svelte'
  import { character, doorways, height, isDummy, isFree, map, width, type Tile } from './map'
  import MeetingRoom from './MeetingRoom.svelte'
  import { appMotion } from './motion.svelte'
  import News from './News.svelte'
  import PeopleList from './PeopleList.svelte'
  import type { Pet } from './pets'
  import { post } from './post'
  import ReportDialog from './ReportDialog.svelte'
  import type { Reported } from './reports'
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

  /** What the user calls the key for something. */
  const key = (action: Action) => appKeys.label(action)
  let letters = $derived(
    `${key('walk_up_key')}, ${key('walk_left_key')}, ${key('walk_down_key')} and ${key('walk_right_key')}`,
  )
  let emoteHint = $derived(emotes.map((emote) => `${key(`${emote}_key`)} ${emote}`).join(', '))

  const floors = {
    lounge_floor: ['#ecdcc3', '#e6d4b8'],
    meeting_room: ['#cfdaea', '#c7d3e5'],
    training_room: ['#d3e3cc', '#cadcc2'],
  } as const

  /** How far down on their tile the feet of everyone are. */
  const FEET = 0.8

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
  /**
   * Who or what the user is telling the admins about (MOD-2). The dialog is not in the panel where
   * it was opened, because the person or the message can go away from there in the meantime.
   */
  let reported = $state.raw<Reported>()
  /** Set while an admin uses their tools, with the person that this is about, if any (MOD-4). */
  let moderating = $state.raw<{ username: string }>()
  /** There is only room for one of them beside the map, and the chat wins. */
  let wantsList = $state(false)
  let isListOpen = $derived(wantsList && !chat.isOpen)
  /** What has become of the walk to someone. */
  let walkNews = $state('')
  let chatPanel = $state<ChatPanel>()
  /** The height of the share notice, which can be on top of what is below it. */
  let noticeHeight = $state(0)
  let mapElement: HTMLElement
  let listButton: HTMLElement
  let chatButton: HTMLElement
  /** The top left corner of what is on the screen, in tiles. */
  let camera = { x: 0, y: 0 }
  /** The exact size of a tile on the page. */
  let tileSize = TILE
  /** The pets on the screen and their owners. The last one is in front of the others. */
  let visiblePets: { owner: string; pet: Pet }[] = []
  /** Where the pointer is on the map, if it is there. */
  let pointer: { x: number; y: number } | undefined

  /** The live connection notices when it worked. */
  async function signOut() {
    problem = ''
    problem = await live.signOut()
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

  /** The browser has given the focus back by now, unless the button is gone. */
  function closeOther() {
    reported = moderating = undefined
    if (!document.activeElement || document.activeElement === document.body) mapElement.focus()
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
    const name = keyName(event.code)
    const direction = appKeys.walk[name]
    const emote = appKeys.emotes[name]
    const isInteract = name === appKeys.current.interact_key
    const isChat = name === appKeys.current.chat_key
    const isAttack = name === appKeys.current.attack_key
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
    const name = keyName(event.code)
    const direction = appKeys.walk[name]
    if (direction) live.walker?.release(direction)
    if (name === appKeys.current.attack_key) live.walker?.stopAttacking()
  }

  function click(event: PointerEvent) {
    // A finger does not move there first.
    point(event)
    if (event.button !== 0) return
    const { x, y } = onMap(event.offsetX, event.offsetY)
    const pointed = petAt(x, y)
    if (pointed) return live.playWithPet(pointed.owner)
    walkNews = ''
    live.walker?.walkTo({ x: Math.floor(x), y: Math.floor(y) })
  }

  function point(event: PointerEvent) {
    pointer = { x: event.offsetX, y: event.offsetY }
  }

  /** The place on the map that is somewhere on the page, in tiles. */
  function onMap(x: number, y: number) {
    return { x: camera.x + x / tileSize, y: camera.y + y / tileSize }
  }

  /** The pet at a place on the map, in tiles. If there is more than one, it is the one in front. */
  function petAt(x: number, y: number) {
    return visiblePets.findLast(({ pet }) => {
      const [across, up] = [x - pet.x - 0.5, pet.y + FEET - y]
      return Math.abs(across) < 0.4 && up > -0.06 && up < 0.76
    })
  }

  /** Draws the map for as long as it is on the page, but not while nobody can see it (ANI-7). */
  function start(canvas: HTMLCanvasElement) {
    const context = canvas.getContext('2d', { alpha: false })!
    let sprites: Sprites | undefined
    let last = performance.now()
    let request = document.hidden ? 0 : requestAnimationFrame(frame)
    function frame(now: number) {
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
    }
    /**
     * Browsers stop by themselves. The desktop app turns off how they save power, so this does not
     * count on it.
     */
    function followVisibility() {
      cancelAnimationFrame(request)
      // From then on, only news from the service changes them.
      if (document.hidden) live.voice.updateVolumes()
      else request = requestAnimationFrame(frame)
    }
    document.addEventListener('visibilitychange', followVisibility)
    return () => {
      document.removeEventListener('visibilitychange', followVisibility)
      cancelAnimationFrame(request)
    }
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

    /** Whether any of what is around a place on the map is on the screen, in tiles. */
    const isVisible = ({ x, y }: Tile, aside: number, above: number) =>
      x >= left - aside && x <= right + aside && y >= top - 1 && y <= bottom + above
    const visible: { person: Person; walker: Me | Other }[] = []
    /** Everyone who can be behind furniture or in front of it. */
    const standing: { owner: string; pet?: Pet; y: number; draw: () => void }[] = []
    for (const person of live.people) {
      const { username: owner } = person
      const walker = owner === live.username ? me : live.others.get(owner)
      if (!walker) continue
      const { pet } = walker
      // Its name can be wider than the pet, but only shows while someone points at it.
      if (pet && isVisible(pet, 1, 2)) {
        standing.push({ owner, pet, y: pet.y, draw: () => drawPet(pet) })
      }
      // The label is wider than the avatar and stands above it, and a bubble above that.
      if (!isVisible(walker, 3, 4)) continue
      visible.push({ person, walker })
      standing.push({ owner, y: walker.y, draw: () => drawPerson(person, walker) })
    }
    // Whoever is further down is in front. Names keep the order from changing.
    const inOrder = (a: string, b: string) => (a === b ? 0 : a < b ? -1 : 1)
    standing.sort((a, b) => a.y - b.y || inOrder(a.owner, b.owner))
    visible.sort(
      (a, b) => a.walker.y - b.walker.y || inOrder(a.person.username, b.person.username),
    )
    visiblePets = standing.flatMap(({ owner, pet }) => (pet ? [{ owner, pet }] : []))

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
      for (; next < standing.length && standing[next]!.y < y + 0.5; next++) standing[next]!.draw()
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
    for (const { pet } of visiblePets) {
      above.push(() => pet.drawMood(context, ...place(pet.x + 0.5, pet.y + FEET), tile, now))
    }
    const spot = pointer && onMap(pointer.x, pointer.y)
    const pointed = spot && petAt(spot.x, spot.y)
    mapElement.style.cursor = pointed ? 'pointer' : ''
    if (pointed) {
      const { pet } = pointed
      const label = sprites.petLabel(pet.name ?? pets[pet.kind].label)
      const [x, y] = place(pet.x + 0.5, pet.y + FEET - 0.85)
      above.push(() => {
        context.drawImage(label, Math.round(x - label.width / 2), y - label.height)
      })
    }
    for (const drawAbove of above) drawAbove()

    function drawPet(pet: Pet) {
      sprites.drawPet(context, pet.kind, pet.pose(now), ...place(pet.x + 0.5, pet.y + FEET))
    }

    function drawPerson(person: Person, walker: Me | Other) {
      const { facing, isSitting, emote, emoteMs } = walker
      const isWalking = walker.isWalking && !isSitting
      const stride = isWalking ? gait[Math.floor(walker.distance * 2.5) % gait.length]! : 0
      // Everyone breathes at a moment of their own.
      const isCalm = isWalking || appMotion.isReduced
      const breath = isCalm ? 1 : 1 + 0.015 * Math.sin(now / 450 + phase(person.username))
      const [avatarX, avatarY] = place(walker.x + 0.5, walker.y + FEET)
      const fight = walker.moves.animate()
      const action = { facing, stride, isSitting, emote, emoteMs, fight }
      const newLevel = walker.newLevel.now
      if (newLevel) drawLevelUp(context, avatarX, avatarY, tile, newLevel.part)
      sprites.drawAvatar(context, person.look, action, avatarX, avatarY, breath)
      if (!isSitting) return
      const front = sprites.furniture(walker.x, walker.y, true)
      context.drawImage(front, ...place(walker.x - margin.side, walker.y - margin.top))
    }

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

<main style:--notice="{noticeHeight}px" {@attach keepFocus(() => mapElement)}>
  <h1 class="for-screen-readers">Twominal Lounge</h1>
  <ShareNotice bind:height={noticeHeight} />
  <div class={['row', { shares: live.voice.largeShare }]}>
    <div class="view">
      <ShareStage />
      <div class="ground">
        <!-- An application handles keys and clicks by itself, but Svelte does not know that. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div
          class="map on-picture"
          tabindex="0"
          role="application"
          aria-label="Map of the lounge. Walk with the arrow keys or {letters}. Press {key('interact_key')} beside a chair or sofa to sit, at a locked door to knock, and beside a pet to play with it. Press {key('chat_key')} to chat. Press {key('mute_key')} to mute or unmute your microphone, also outside the map. Press {key('attack_key')} to attack someone in front of you, just for fun, or a dummy in the training room to earn EXP. Emotes: {emoteHint}."
          onkeydown={press}
          onkeyup={release}
          onblur={() => live.walker?.releaseAll()}
          onpointerdown={click}
          onpointermove={point}
          onpointerleave={() => (pointer = undefined)}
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
        onreport={(message) => (reported = message)}
        onclose={closeChat}
      />
    {:else if isListOpen}
      <PeopleList
        id="people"
        onwalk={walkToPerson}
        onmessage={writeTo}
        onreport={(username) => (reported = { username })}
        onmoderate={(username) => (moderating = { username })}
        onclose={closeList}
      />
    {/if}
  </div>

  <div class="panel">
    <p class="user">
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
      Walk with the arrow keys or {letters}, or click a spot on the map. Press {key('interact_key')}
      beside a chair or sofa to sit, at a locked door to knock, and beside a pet to play with it. You
      can also click any pet, or point at it to see its name. Press {key('chat_key')} to chat, and
      {key('mute_key')} to mute or unmute your microphone.
    </p>
    <p>
      Press {key('attack_key')} to attack someone in front of you, just for fun. A shield marks those
      who are out of all fights. Beat the dummies in the training room to earn EXP. Each level makes
      you stronger.
    </p>
    <p>Emotes: {emoteHint}</p>
    <p role="status">{walkNews}</p>
    <VoicePanel />
    <MeetingRoom />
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
      {#if live.isAdmin}
        <button onclick={() => (moderating = { username: '' })}>Admin tools</button>
      {/if}
      <button onclick={signOut}>Sign out</button>
      <button onclick={() => (doing = 'delete_account')}>Delete account</button>
    </div>
    <p role="alert">{problem}</p>
  </div>

  {#if reported}
    <ReportDialog {reported} onclose={closeOther} />
  {:else if moderating}
    <AdminTools username={moderating.username} onclose={closeOther} />
  {:else if !doing}
    <News />
  {:else if doing === 'delete_account'}
    <DeleteAccount {ondeleted} onclose={closeDialog} />
  {:else if doing === 'settings'}
    <Settings onclose={closeDialog} />
  {:else if live.me}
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

  @media (min-height: 30rem) {
    main {
      scroll-padding-top: var(--notice);
    }
  }

  .row {
    display: flex;
    flex: 1 0 15rem;
    min-height: 0;
    /* Panels slide in from beside it. */
    overflow-x: clip;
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

  /* Dims the map in dark, which has the same colors in both themes (THM-3). */
  .map::after {
    content: '';
    position: absolute;
    inset: 0;
    background: light-dark(transparent, rgb(20 16 28 / 0.35));
    transition: background-color var(--theme-fade);
    pointer-events: none;
  }

  /* There is no room for a panel beside the map. */
  @media (max-width: 40rem) {
    .row {
      flex: none;
      flex-direction: column;
    }

    .view {
      flex: none;
    }

    .ground,
    .shares .ground {
      flex: 0 0 15rem;
    }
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
    font-weight: bold;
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
