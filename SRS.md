# Twominal Lounge: Software Requirements Specification

| | |
|---|---|
| **Version** | 1.1, draft for review |
| **Date** | 2026-12-22 |
| **Covers** | First public release, web and desktop |

Twominal Lounge is a free online lounge in the style of Gather. People walk animated avatars around one shared 2D map and talk to whoever is nearby. They can also share their screens and draw on them together, fight for fun, train for EXP, and bring a pet.

This document says what the product must do. It does not choose languages, frameworks, libraries or hosting. PostgreSQL is the only technology named, because the brief requires it. Section 7 lists every line of the brief.

How to read it:

- Each line with an ID, such as MAP-1, is a requirement. Lines marked *(optional)* can wait until after the first release.
- Names in `code style` are settings in the config file. Section 5 lists them with their starting values.
- Section 8 lists what the brief left open and what this document assumes.

## 1. Scope

### 1.1 In scope

- One shared lounge with avatars, statuses, nearby voice and video, meeting rooms and chat
- Screen sharing with shared cursors and drawing
- Open PvP, a training room that gives EXP, and pets
- Accounts, blocking, reporting and basic admin tools
- A web app and a desktop app

### 1.2 Out of scope

- Plans, trials, payments and paid items
- Organizations, workspaces, teams or any other kind of tenant
- A map editor or custom offices
- Control of another person's apps, which Multi offered alongside cursors and drawing
- Recording, AI meeting notes and calendar links
- Mobile apps, guest access and languages other than English

### 1.3 Terms

| Term | Meaning |
|---|---|
| Lounge | The one map that all users share |
| Lounge floor | The open part of the map, outside the meeting rooms and the training room |
| Tile | The unit of distance on the map; an avatar takes up about one tile |
| Connected | Able to hear and see each other, because two users are close together or in the same meeting room |
| Share | A screen or window that a user is showing to the people they are connected to |
| EXP | Experience points, earned by beating dummies in the training room |
| Dummy | A practice target in the training room |
| Operator | The person or team that runs the service |
| Admin | A user who can act on reports and remove people |

## 2. Overall description

### 2.1 Service and users

- **SVC-1** Twominal Lounge is one hosted service. Users open it in a browser or install the desktop app. Nobody needs to run a server of their own.
- **SVC-2** Every feature is free for every user. There are no plans, trials, payments or paid items.
- **SVC-3** There are no tenants. All users share one lounge and one set of rules.
- **SVC-4** There are two roles: user and admin.
- **SVC-5** The name "Twominal Lounge" appears in the page title, on the sign-in page, in the desktop window title and on the splash screen.

### 2.2 Web and desktop

- **PLT-1** The web app and the desktop app use the same accounts and the same lounge. They have the same features, apart from these differences:

| | Web | Desktop |
|---|---|---|
| Splash screen | No | Yes |
| Push to talk while another app is in front | No | Yes |
| Where a sharer sees cursors and drawings | On a preview inside the app | On top of the real screen |
| Notifications | Through the browser, if the user allows it | Through the operating system |
| Updates | On reload | Checked at launch |

- **PLT-2** The web app works in the current and previous major versions of Chrome, Edge, Firefox and Safari on a computer.
- **PLT-3** The desktop app runs on the current and previous major versions of Windows and macOS.
- **PLT-4** On a phone or tablet, the web app explains that it needs a computer.
- **PLT-5** An app that is too old for the service says so and offers to reload (web) or update (desktop).

### 2.3 Architecture

- **ARC-1** The server side is one program. It handles accounts, the live lounge, game rules and chat, and it delivers the web app.
- **ARC-2** One PostgreSQL database is the only data store. There is no separate cache, message queue or search service.
- **ARC-3** Voice, video and shares may use one separate relay process if the chosen media component needs it. The program starts that process and passes it its settings, so there is still one config file. No other extra process is allowed.
- **ARC-4** One copy of the program runs at a time. Extra capacity comes from a bigger machine, not from more copies.
- **ARC-5** The web and desktop apps share one interface and behave the same way. Separate desktop code exists only for the differences in section 2.2.
- **ARC-6** Setting up a new server takes three things: the program, the config file and a PostgreSQL server.

### 2.4 Assumptions

- The hosting in front of the service gives it a secure (https) address. Browsers only allow microphone, camera and screen capture on secure pages.
- Most users are in the same region as the server. The delay targets in section 6.1 depend on this.
- Terms of use, a privacy notice and a minimum age are settled before public launch. Strangers will be talking to each other here, and this document does not cover the legal side.

## 3. Features

### 3.1 Accounts

- **ACC-1** Anyone can create an account with a username and a password. No email address, phone number or payment details are asked for.
- **ACC-2** A username has 3 to 20 characters: letters A to Z, digits and underscores. It is unique regardless of capitals, and it is the name other people see.
- **ACC-3** A password has at least 12 characters. There are no other rules about its contents.
- **ACC-4** Sign-up shows a recovery code once. The code lets the user set a new password, which signs out every device and creates a new code. The screen warns that an account cannot be recovered without the password or the code.
- **ACC-5** A first-time user picks an avatar look and a pet. Both steps can be skipped, and both choices can be changed later.
- **ACC-6** A device stays signed in until the user signs out or leaves it unused for `session.days` days.
- **ACC-7** An account can be in the lounge from one device at a time. Entering from a second device ends the visit on the first, which shows the user why.
- **ACC-8** A user can delete their account by entering their password. This removes everything stored about them at once.

### 3.2 Map and movement

- **MAP-1** The lounge is one 2D map seen from above, and all users are on it together. It has these areas:

| Area | Who you can hear | Fighting | EXP |
|---|---|---|---|
| Lounge floor | People nearby, quieter with distance | Open PvP | None |
| Meeting rooms, at least six | Everyone in the room | None | None |
| Training room | People nearby, quieter with distance | Dummies only | Yes |

- **MAP-2** Users move with the arrow keys or W, A, S and D. They can also click a spot, and the avatar walks there around obstacles.
- **MAP-3** Walls and furniture block movement. Avatars and pets never block anyone, so nobody can hold a doorway.
- **MAP-4** Each visit starts at the entrance on the lounge floor.
- **MAP-5** The username, level and status show above each avatar.
- **MAP-6** A people list shows everyone in the lounge with their status and area. From it, a user can walk to someone, message them, block them or report them.
- **MAP-7** Avatars can sit on chairs and sofas.
- **MAP-8** An avatar is built from ready-made parts: skin, hair, outfit and colors. Every part is available from the start.
- **MAP-9** Anyone in a meeting room can lock it. People outside can then only knock, and anyone inside can let them in. Anyone inside can also unlock it, and it unlocks when the last person leaves.
- **MAP-10** The lounge holds `lounge.capacity` people. When it is full, new arrivals see their place in line and are let in automatically.
- **MAP-11** The map ships with each release. Users cannot edit it.

### 3.3 Status

- **STA-1** Every user has one status. If more than one applies, the one higher in this table wins. Do not disturb stays on until the user turns it off, also when they leave the lounge or change to another device.

| Status | When | Effect |
|---|---|---|
| Do not disturb | The user turns it on | Not connected to anyone outside meeting rooms, protected in PvP, notifications silent |
| In a meeting | The user is in a meeting room | None beyond the room's own rules |
| Away | No key press, pointer movement or speech in the app for `presence.away_minutes` minutes | Microphone muted, camera off, protected in PvP |
| Available | At all other times | None |

### 3.4 Voice and video

- **VOC-1** Two users are connected when they are in the same meeting room. On the lounge floor and in the training room, they are connected when they are in the same area and within `voice.range_tiles` tiles of each other. Users in different areas are never connected. Do not disturb (STA-1) and blocking (MOD-1) also prevent a connection.
- **VOC-2** A connection always works both ways, so nobody can listen in unseen. The screen always shows who the user is connected to.
- **VOC-3** In a meeting room, every voice is at full volume. Elsewhere, a voice is at full volume up to `voice.full_volume_tiles` tiles away and fades to silence at `voice.range_tiles`.
- **VOC-4** A meeting room holds up to `voice.max_people` people, and a full room cannot be entered. Elsewhere, the same limit counts a user plus everyone they are connected to, and the nearest people are connected first.
- **VOC-5** The microphone is muted and the camera is off each time a user enters the lounge.
- **VOC-6** A user who turns the camera on appears in a small video tile to the people they are connected to. The camera is never required.
- **VOC-7** An animated marker on the avatar and the video tile shows who is speaking.
- **VOC-8** A user can turn down or mute any other person for themselves.
- **VOC-9** Users can choose and test their microphone, speaker and camera before entering for the first time on a device, and later in settings.
- **VOC-10** If microphone or camera access is refused, the app explains how to allow it. Everything else keeps working.
- **VOC-11** Echo and steady background noise are reduced.
- **VOC-12** Voice, video and shares work from behind ordinary home and office routers, with no set-up by the user.

### 3.5 Push to talk

- **PTT-1** Push to talk is off by default. Users turn it on in settings.
- **PTT-2** While it is off, the microphone button mutes and unmutes, and an unmuted microphone stays open.
- **PTT-3** While it is on, the microphone sends sound only while the key is held. The key replaces the microphone button.
- **PTT-4** The default key is V, and the user can change it. Typing in a text field never opens the microphone.
- **PTT-5** Sound carries on for 200 ms after the key is released, so the last word is not cut off.
- **PTT-6** If the app loses focus while this key is held, the microphone closes.
- **PTT-7** On desktop, the user can set a second key or combination that works while another app is in front. None is set by default, so typing in another app never opens the microphone by surprise.
- **PTT-8** Turning push to talk off leaves the microphone muted.
- **PTT-9** The microphone button always shows whether sound is being sent.

### 3.6 Chat

- **CHT-1** There are three kinds of chat: Lounge (everyone), Nearby (the people the user is connected to) and Direct (one person).
- **CHT-2** Nearby messages also appear in a speech bubble above the avatar.
- **CHT-3** Messages are plain text with emoji and clickable links, up to 500 characters. Files cannot be sent.
- **CHT-4** Lounge and direct messages are kept for `chat.retention_days` days and then deleted. Nearby messages are never stored.
- **CHT-5** Direct messages sent to someone who is offline are there when they return.
- **CHT-6** Users can delete their own messages for everyone. *(optional)*
- **CHT-7** New direct messages show an unread count and a notification.

### 3.7 Screen sharing

- **SHR-1** A user can share a whole screen or a single window with the people they are connected to.
- **SHR-2** Several people can share at the same time. A viewer sees one share large and the others as thumbnails.
- **SHR-3** A viewer stops receiving a share as soon as they are no longer connected to the sharer.
- **SHR-4** The sharer sees a notice for as long as the share lasts, with a button to stop it.
- **SHR-5** Shares favor sharp text over smooth motion, at up to 1920 × 1080 and at least 10 frames per second.

### 3.8 Shared cursors and drawing

- **CUR-1** Everyone on a share has their own cursor on it. Cursors are always on, and each one shows its owner's name and color.
- **CUR-2** No two people on the same share have the same color.
- **CUR-3** Pressing and dragging on a share draws a freehand line in the user's color. Everyone on the share sees the line while it is being drawn.
- **CUR-4** The sharer can draw too. On desktop, they first switch on drawing from the share notice. At all other times, every click and key goes straight through to the app underneath.
- **CUR-5** A line fades `share.fade_seconds` seconds after it is finished. The sharer can switch the share to keep lines until they are cleared.
- **CUR-6** Cursors and lines are tied to the shared picture, so they land on the same spot for everyone at any window size.
- **CUR-7** The sharer can turn off other people's cursors, turn off drawing, and clear all lines. Each person can erase their own lines.
- **CUR-8** On desktop, the sharer sees cursors and lines on top of the real screen or window, and they follow the window if it moves. This overlay must not be captured in the share, or viewers would see every mark twice.
- **CUR-9** On the web, the sharer sees cursors and lines on a preview inside the app, because a web page cannot draw over other windows.
- **CUR-10** Cursors and lines are only marks. Nobody can click or type in another person's apps.
- **CUR-11** Cursors and lines are never stored, and they disappear when the share ends.

### 3.9 Open PvP

- **PVP-1** On the lounge floor, any user can attack any other user at any time. There is no request or accept step.
- **PVP-2** Protected users cannot attack other users or be attacked. Protection starts at once, even in the middle of a fight, and a marker shows who has it. These users are protected:
  - anyone in a meeting room or the training room
  - anyone who is Away or on Do not disturb
  - anyone in the first `pvp.protect_seconds` seconds after arriving or getting up from a knockout, unless they attack first
- **PVP-3** Higher levels are stronger. At level 1, a user has `pvp.health` health and each hit takes `combat.damage` health. Every level above 1 adds `training.strength_percent` percent of those two values. Speed, reach and attack rate are the same at every level, and outfits and pets make no difference. The starting values give:

| Level | Health | Damage per hit | Hits to knock out a level 1 user | Hits a level 1 user needs in return |
|---|---|---|---|---|
| 1 | 100 | 10 | 10 | 10 |
| 10 | 118 | 11.8 | 9 | 12 |
| 25 | 148 | 14.8 | 7 | 15 |
| 50 | 198 | 19.8 | 6 | 20 |

- **PVP-4** There is one attack. It hits the nearest person in front of the attacker within `combat.reach_tiles` tiles, and it can be used once every `combat.cooldown_ms` milliseconds.
- **PVP-5** Health refills after `pvp.heal_seconds` seconds without being hit. A health bar shows only while health is below full.
- **PVP-6** At zero health, the avatar is knocked out for `pvp.knockout_seconds` seconds, then gets up on the same spot with full health.
- **PVP-7** Fights have no stakes. They give no EXP, take nothing away, and are not recorded or ranked.
- **PVP-8** Voice, video, chat and shares carry on through fights and knockouts.

### 3.10 Training room and EXP

- **TRN-1** The training room has at least eight dummies. Dummies do not hit back.
- **TRN-2** The attack works on dummies as it does in PvP, so higher levels beat them faster. A dummy has `training.dummy_health` health and comes back `training.respawn_seconds` seconds after it is beaten.
- **TRN-3** When a dummy is beaten, everyone who hit it gets `training.exp_per_dummy` EXP.
- **TRN-4** Beating dummies is the only way to get EXP, and EXP is never lost.
- **TRN-5** Everyone starts at level 1. Going from level n to level n + 1 takes n × `training.level_step` EXP, up to level `training.max_level`, where EXP stops counting. With the starting values, reaching level 2 takes 100 EXP in total, level 5 takes 1,000 and level 10 takes 4,500.
- **TRN-6** Each level makes a user stronger in fights, as PVP-3 describes. Levels unlock nothing, and every pet and outfit is available from the start.
- **TRN-7** A level-up refills health to the new maximum and plays an animation that people nearby can see.

### 3.11 Pets

- **PET-1** A user can have one pet of each kind, with one out at a time. They can swap it or send it home whenever they like.
- **PET-2** The first release has at least six kinds of pet, all available from the start.
- **PET-3** The owner gives each pet a name of 1 to 20 characters and can change it. The name shows when someone points at the pet.
- **PET-4** A pet follows its owner and walks around furniture. If it falls more than eight tiles behind, it reappears beside the owner.
- **PET-5** Clicking any pet plays a happy reaction that people nearby can see.
- **PET-6** Pets are company only. They cannot attack, be attacked, earn EXP or block anyone.

### 3.12 Animation

- **ANI-1** These things are animated:

| What | Animations |
|---|---|
| Avatars | Idle, walk in four directions, sit, attack, get hit, knocked out, get up, level up, emotes |
| Pets | Idle, walk, sleep when the owner stays still, happy reaction, celebrate a level-up |
| Dummies | Idle, get hit, beaten, come back |
| Interface | Panels, messages, speaking marker, status changes, theme changes |
| Splash screen | Logo |

- **ANI-2** There are at least six emotes, including wave, clap, laugh and dance. Everyone who can see the avatar sees the emote.
- **ANI-3** Other people's avatars glide between position updates, with no visible jumps on a normal connection.
- **ANI-4** Interface animations last 200 ms or less and never hold up input.
- **ANI-5** Reduced motion follows the operating system's setting and can also be set by hand. When it is on, there is no screen shake, flashing or looping decoration, and panels open without sliding. Avatars and pets still walk.
- **ANI-6** Nothing flashes more than three times a second.
- **ANI-7** The map stops animating while the app is hidden or minimized, to save power. Voice, chat and notifications carry on.

### 3.13 Themes

- **THM-1** Users choose Dark, Light or System. System is the default.
- **THM-2** System follows the device's setting and changes with it while the app is open.
- **THM-3** The theme covers every panel, the sign-in page and the splash screen. The map uses the same artwork in both themes and is dimmed in dark.
- **THM-4** The choice is saved to the account and remembered on the device, so the splash screen and sign-in page can use it before the user signs in.
- **THM-5** The app never shows the wrong theme for a moment while opening.

### 3.14 Splash screen (desktop only)

- **SPL-1** The desktop app shows a splash screen at every launch. The web app never shows one.
- **SPL-2** It shows the name, an animated logo, the version number and what is happening, such as connecting or updating.
- **SPL-3** It stays for at least one second, then closes as soon as the main window is ready.
- **SPL-4** If the service cannot be reached within 10 seconds, the splash screen closes and the main window offers a retry button.

### 3.15 Settings and keys

- **SET-1** Users can change these settings, and each change applies at once:

| Setting | Choices | Default | Saved to |
|---|---|---|---|
| Theme | Dark, light, system | System | Account and device |
| Push to talk | On, off | Off | Account |
| Push-to-talk key | Any free key | V | Account |
| Push-to-talk key while another app is in front (desktop) | None, or any key or combination | None | Device |
| Microphone, speaker, camera | Any connected device | The system's default | Device |
| Voice volume | 0 to 100% | 100% | Account |
| Effects volume | 0 to 100% | 50% | Account |
| Reduced motion | System, on, off | System | Account |
| Notifications | On, off | On | Device |

- **SET-2** These are the default keys:

| Action | Key |
|---|---|
| Move | Arrow keys, or W, A, S and D |
| Attack | F |
| Interact: sit, knock, play with a pet | E |
| Emotes | 1 to 6 |
| Open chat | T |
| Mute or unmute | M |
| Push to talk, when it is on | V |

- **SET-3** None of these keys act while the user is typing in a text field. Mute and push to talk work anywhere else in the app. The other keys work only while the map is in focus.
- **SET-4** Users can change every key in SET-2, and one key cannot have two jobs. *(optional)*

### 3.16 Safety and moderation

- **MOD-1** A user can block another user. The two are then never connected, and they cannot message or attack each other. The blocked person is not told.
- **MOD-2** A user can report another user or a message, with a reason and an optional note. A reported message is copied into the report. Nearby messages cannot be reported, because they are never stored.
- **MOD-3** Admins are the usernames listed under `admins` in the config file. The list applies to accounts that exist when the service starts. A listed name that has no account cannot be registered, so nobody can claim an admin's name. A new admin therefore signs up first and is added to the list afterwards.
- **MOD-4** Admins can read reports, delete messages, clear a pet's name, mute a user for everyone, remove a user from the lounge, and ban a user for a set time or for good. A mute only stops the voice. Admins can end a mute or a ban early, and cannot mute, remove or ban each other. An admin does not see reports about themselves.
- **MOD-5** Every admin action is logged with who did it, to whom and when.

## 4. Data

### 4.1 Database

- **DB-1** All stored data is in one PostgreSQL database.
- **DB-2** The data model is defined in code through an ORM (code-first). The schema and its migrations are generated from that code and are never written separately by hand.
- **DB-3** Every time the service starts, it does the following by itself before letting users in:
  1. Connects to the PostgreSQL server.
  2. Creates the database if it does not exist.
  3. Applies every migration that has not run yet, in order.
- **DB-4** If a migration fails, it is undone as a whole, and the service stops with a message that names it.
- **DB-5** If the database is newer than the program, the service stops and changes nothing.
- **DB-6** No table is partitioned. A daily clean-up deletes expired messages and sign-ins instead.
- **DB-7** The database account in the config file needs the right to create databases the first time the service starts. After that, it only needs full rights on its own database.

### 4.2 What is stored

- **DAT-1** The database holds these records about users and nothing else:

| Record | Contents |
|---|---|
| User | Username, password hash, recovery code hash, avatar look, total EXP, settings, sign-up date, last visit, end date of any mute or ban |
| Sign-in | User, token hash, device name, last use |
| Pet | Owner, kind, name, whether it is out |
| Message | Sender, recipient or lounge, text, time sent, when a direct message was read, whether a block kept it from the recipient |
| Block | Who blocked whom |
| Report | Who reported whom, reason, note, copied message and the ID of the original, time, outcome |

- **DAT-2** Voice, video, shares, cursors, drawings, nearby messages, positions and fights are never recorded or stored.
- **DAT-3** Level is worked out from total EXP and is not stored, so the level numbers can change later without touching user data.

## 5. Configuration

- **CFG-1** Every server setting is in one text file next to the program.
- **CFG-2** The service does not read settings from environment variables, secret stores, vaults or any other file.
- **CFG-3** The database password is plain text in this file, by design. The file must therefore be readable only by the account that runs the service and stay out of version control. The password never appears in logs, error messages or anything sent to users. The release includes a sample file with no real password in it.
- **CFG-4** The database password is the only secret the service is given. Anything else of that kind, such as sign-in tokens, the service creates by itself while running.
- **CFG-5** The file is read once, at start. Changes take effect after a restart.
- **CFG-6** A setting that is left out uses its starting value. If the file or a required setting is missing, or a value is not valid, the service stops and says which one.
- **CFG-7** The web and desktop apps have no config file. They get the values they need from the service, and the desktop app has the service's address built in.

The numbers below are starting values to tune during testing. With them, a knockout between users of the same level takes 10 hits, and a level 1 user beats a dummy in 5.

| Setting | Starting value | Meaning |
|---|---|---|
| `server.address` | 0.0.0.0 | Network address the service listens on |
| `server.port` | 8080 | Port the service listens on |
| `database.host` | localhost | PostgreSQL server |
| `database.port` | 5432 | PostgreSQL port |
| `database.name` | twominal_lounge | Database, created at first start if missing |
| `database.user` | Required | Database account |
| `database.password` | Required | Database password, in plain text |
| `admins` | Empty | Usernames that have the admin role |
| `lounge.capacity` | 200 | Most people in the lounge at once |
| `session.days` | 30 | Days a device stays signed in without use |
| `presence.away_minutes` | 10 | Minutes without activity before a user is Away |
| `chat.retention_days` | 30 | Days that lounge and direct messages are kept |
| `voice.address` | This computer's address | Public IP address that the apps send voice, video and shares to |
| `voice.port` | 8081 | Port for voice, video and shares, for both UDP and TCP |
| `voice.full_volume_tiles` | 3 | Distance up to which voices are at full volume |
| `voice.range_tiles` | 6 | Distance at which voices reach silence and connections end |
| `voice.max_people` | 10 | Most people in a meeting room; elsewhere, a user plus everyone they are connected to |
| `share.fade_seconds` | 5 | Time before a finished line fades |
| `combat.damage` | 10 | Health taken by one hit from a level 1 user |
| `combat.reach_tiles` | 1.5 | How far an attack reaches |
| `combat.cooldown_ms` | 500 | Shortest time between two attacks |
| `pvp.health` | 100 | Health of a level 1 user |
| `pvp.heal_seconds` | 10 | Time without being hit before health refills |
| `pvp.knockout_seconds` | 3 | Time spent knocked out |
| `pvp.protect_seconds` | 5 | Protection after arriving or getting up |
| `training.dummy_health` | 50 | Health of a dummy |
| `training.respawn_seconds` | 3 | Time before a beaten dummy comes back |
| `training.exp_per_dummy` | 10 | EXP for beating a dummy |
| `training.level_step` | 100 | EXP step in the level formula (TRN-5) |
| `training.max_level` | 50 | Highest level |
| `training.strength_percent` | 2 | Extra health and damage for each level above 1, as a percentage of the level 1 values |

## 6. Quality

### 6.1 Performance

Delays are measured between users in the same region as the server.

| ID | Measure | Target |
|---|---|---|
| **PRF-1** | Time until others see a movement, a cursor or a line being drawn | At most 150 ms, 95% of the time |
| **PRF-2** | Time from speaking to being heard | At most 250 ms, 95% of the time |
| **PRF-3** | Frame rate with 50 avatars and their pets on screen, on a mid-range laptop | 60 per second, never below 30 |
| **PRF-4** | Opening the web page to standing in the lounge, already signed in, at 20 Mbit/s | At most 5 seconds |
| **PRF-5** | Launching the desktop app to seeing the splash screen | At most 1 second |
| **PRF-6** | Launching the desktop app to standing in the lounge, already signed in, with no update to install | At most 5 seconds |
| **PRF-7** | People in the lounge at once with every target above still met | 200 |

### 6.2 Reliability

- **REL-1** An app that loses its connection reconnects by itself. If it is back within 60 seconds, the user returns to the same spot, even in a locked meeting room.
- **REL-2** The service is ready within 30 seconds of starting, not counting migrations. After a restart, the apps reconnect by themselves and users arrive at the entrance.
- **REL-3** A crash loses at most the last 10 seconds of EXP. Every other change is saved before the user is told it worked.
- **REL-4** The service is up for 99% of each month, which allows about 7 hours for updates and faults.
- **REL-5** The operator backs up the database every day and has tested restoring it before launch.
- **REL-6** The service keeps a log of starts, migrations, errors and admin actions. The log never contains passwords, sign-in tokens or message text.

### 6.3 Security

- **SEC-1** All traffic between the apps and the service is encrypted.
- **SEC-2** The server decides positions, hits, damage, EXP, levels and room access. It rejects moves that are too fast or go through walls, and attacks that are out of reach or too soon.
- **SEC-3** Voice, video, shares, cursors, lines and nearby messages are delivered only to connected users. Hiding them on the receiving screen is not enough.
- **SEC-4** Passwords and recovery codes are stored only as salted, slow hashes. Sign-in tokens are random, and only their hashes are stored.
- **SEC-5** The service limits failed sign-ins (5 a minute per account), sign-ups (20 an hour per network address), messages (10 in 10 seconds per user) and reports (5 an hour per user).
- **SEC-6** Text from users is always shown as text and never treated as code.

### 6.4 Accessibility

- **ACS-1** Everything outside the map meets WCAG 2.2 level AA in both themes. This includes full keyboard use, screen reader labels and text contrast of at least 4.5 to 1.
- **ACS-2** Color is never the only signal. Cursors carry names, and each status has an icon and a label.

## 7. Acceptance checklist

| Line in the brief | Covered by | How to check it |
|---|---|---|
| Application like Gather | MAP-1 to MAP-11, STA-1, VOC-1 to VOC-12, CHT-1 to CHT-7 | Two users walk up to each other and talk without sending a link or starting a call |
| Named Twominal Lounge | SVC-5 | The name shows in all four places |
| Animation | ANI-1 to ANI-7 | Every animation in ANI-1 plays, and reduced motion calms them as ANI-5 says |
| Dark, light and system, with system as the default | THM-1 to THM-5 | A new account on a device set to dark opens in dark, and turns light when the device does |
| Open PvP for fun | PVP-1 to PVP-8 | One user attacks another on the lounge floor with no accept step, and nobody's EXP changes |
| Training room for EXP | TRN-1 to TRN-7 | Beating a dummy adds 10 EXP, nothing outside the training room adds any, and a level 10 user knocks out a level 1 user in 9 hits |
| Pet | PET-1 to PET-6 | A pet follows its owner around the lounge, and other users see it |
| PostgreSQL, auto-migrate including create database | DB-1, DB-3 to DB-5, DB-7 | Starting the service against an empty PostgreSQL server creates the database and tables, then opens the lounge |
| No partition, ORM code-first | DB-2, DB-6 | No table is partitioned, and a model change in code produces the next migration |
| Push to talk, off by default | PTT-1 to PTT-9 | A new account has it off. With it on, others hear the user only while the key is held |
| Shared cursors and drawing like Multi | SHR-1 to SHR-5, CUR-1 to CUR-11 | Three people on a share see each other's named cursors, and a circle drawn by one lands on the same spot for all |
| Simple architecture | ARC-1 to ARC-6 | A clean machine runs the service with only the program, the config file and a PostgreSQL server |
| Single config file, no env, no secret, no vault | CFG-1 to CFG-7 | The service runs with no environment variables of its own, and every setting is in the one file |
| Software as a service, free, no subscription, no tenant, users | SVC-1 to SVC-4, ACC-1 to ACC-8 | A new visitor signs up, lands in the same lounge as everyone else, and never sees a price or an organization |
| Splash screen, desktop only | SPL-1 to SPL-4 | It appears at every desktop launch and never on the web |
| Web and desktop | PLT-1 to PLT-5 | One user on the web and one on the desktop app meet and talk in the lounge |

Settings and keys (SET), moderation (MOD), stored data (DAT), performance (PRF), reliability (REL), security (SEC) and accessibility (ACS) have no line of their own in the brief. They are additions that a public service needs.

## 8. Points to confirm

| The brief leaves open | This document assumes | Where |
|---|---|---|
| What "no secret" means | There is no secret store. The database password is plain text in the config file, and the service is given no other secret | CFG-2 to CFG-4 |
| What "no tenant, users" means | Everyone has an account, and all accounts share one lounge that holds 200 people at once | SVC-3, MAP-10 |
| How people sign in | Username, password and a recovery code, because email or outside sign-in would need more credentials. The cost is that a lost password and code mean a lost account, and a banned person can sign up again under a new name | ACC-1 to ACC-4 |
| How open PvP is | Anyone on the lounge floor can be attacked without agreeing. Meeting rooms, the training room, Away and Do not disturb are safe | PVP-1, PVP-2 |
| How much stronger a level makes someone | Each level above 1 adds 2% health and 2% damage. A level 50 user knocks out a level 1 user in 6 hits, and the level 1 user needs 20 hits to do the same | PVP-3, `training.strength_percent` |
| What pets do | They follow, react and have names. They do not fight | PET-6 |
| How the microphone works with push to talk off | A mute button, with the microphone muted on arrival | VOC-5, PTT-2 |
| Where cursors and drawing appear | On shared screens only, with no control of other people's apps | CUR-1, CUR-10 |
| Which desktop systems | Windows and macOS | PLT-3 |
| Who moderates | Admins named in the config file. The brief does not mention moderation, but a public voice lounge needs someone who can remove people | MOD-3, MOD-4 |
| All numbers | The brief gives none, so every number here is a starting value to test | Sections 3, 5 and 6 |
