# Running Twominal Lounge

These steps are for one Linux server with systemd, Docker and the Docker Compose plugin. Run the commands in this folder, as an account that may use Docker.

`compose.yaml` runs three containers: the service (`lounge`), PostgreSQL (`database`) and the daily backup (`backup`).

## Set up a server

1. Create the config file. It has to belong to account 10001, which runs the service:

   ```sh
   sudo install -m 600 -o 10001 config.sample.toml config.toml
   ```

2. Fill in these settings with `sudoedit config.toml`:

   ```toml
   database.user = "lounge"
   database.password = "a long password of your own"
   database.host = "database"
   voice.address = "the public IP address of this server"
   ```

   Browsers send voice, video and shares straight to `voice.address`. It has to be an IP address, and not a name. If the server is behind a router, use the address of the router, and let it pass port 8081 on to the server.

3. Start the database, and create the account. Enter the password from the config file when it asks:

   ```sh
   docker compose up -d backup
   docker compose exec backup createuser --createdb --pwprompt lounge
   ```

4. Start the service:

   ```sh
   docker compose up -d --build
   docker compose logs lounge
   ```

   The last line of the log says `Twominal Lounge is ready`.

5. Point the https proxy on this server to `127.0.0.1:8080`, and let it pass WebSockets through. Nothing else can reach that address.

   The proxy also has to add the visitor's network address to the end of the `X-Forwarded-For` header. Caddy does this by itself. nginx needs this line next to `proxy_pass`:

   ```nginx
   proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
   ```

   Each network address can create 20 accounts an hour. Without the header, all visitors together can only create 20. The same happens to visitors who share an address, for example behind a second proxy or a CDN in front of this one.

6. Let everyone reach port 8081, with both UDP and TCP. Voice, video and shares go through it, and they are encrypted. A firewall at your hosting provider may need a rule for this too.

   To check it, open the lounge in two browsers that are in different networks, such as two computers, one of them connected through a phone with Wi-Fi turned off. The lounge does not open on the phone itself. Put both avatars next to each other, unmute the microphone and turn on the camera on one device, and listen and watch on the other.

   Video and shares need most of the bandwidth. The server sends up to about 2.5 Mbit/s to each user, when nine others near them have their cameras on. In a full lounge where everyone has nine cameras on screen, that is about 500 Mbit/s.

   Each user who looks at a share gets up to about 3 Mbit/s more, and 0.15 Mbit/s for each thumbnail of another one. A share that nine others look at adds up to 27 Mbit/s. In a full lounge where everyone looks at a share, that is about 600 Mbit/s. Shares need much less while nothing moves in them. The cursors and lines on a share go through the https address, and add about 0.03 Mbit/s to each user for everyone else who points or draws at that moment.

## Choose the admins

Admins read the reports, and can delete messages, clear the names of pets, and mute, remove or ban people. They have an **Admin tools** button in the lounge.

1. Let them sign up in the lounge first.

2. Add their usernames with `sudoedit config.toml`:

   ```toml
   admins = ["first_admin", "second_admin"]
   ```

3. Restart the service, which ends all visits for a moment:

   ```sh
   docker compose restart lounge
   ```

To take the role away from someone, remove the name and restart the service again. Admins cannot mute, remove or ban each other, so this is also the first step against an admin who misuses the role.

Nobody can sign up with a name that is in the list. The log has a line for each name there that has no account, for example because of a typing mistake.

## Update

If the update changes the web app, [check the browsers](#check-the-browsers) first.

Make a backup, so that there is a way back:

```sh
docker compose exec backup sh /backup.sh /backups
git pull
docker compose up -d --build
docker compose restart backup
```

If your server is from before the lounge had voice, add `voice.address` to `config.toml` first, and open port 8081. Steps 2 and 6 of the set-up explain both. Without them, everything but voice, video and shares works.

The service applies new migrations by itself. An older version does not start with a database that a newer one has changed, so going back also means restoring that backup.

## Check the browsers

The web app has to work in the current and previous major versions of Chrome, Edge, Firefox and Safari on a computer. Check this before each update of the server that changes the web app.

### What a script checks

A script signs up, signs in, walks, talks, turns on the camera, writes and shares a screen, and checks that the other person gets all of it. That person uses Chrome. Start it on GitHub:

```sh
gh workflow run browsers.yml --repo two-net/twominal-lounge
gh run list --workflow browsers.yml --repo two-net/twominal-lounge
```

All four jobs have to pass. Their logs say which versions they have checked: two of Chrome, Edge and Firefox each, and the current one of Safari.

GitHub has no Mac with the previous Safari, so run the script on one that still has it, such as a Mac or a virtual machine that has not been updated. It needs Rust, Node, pnpm and this repository:

```sh
safaridriver --enable
BROWSER=safari cargo test --locked --test browsers -- --ignored --nocapture
```

The first line is only needed once, and asks for the password of the Mac. The log says which version it was. While the script runs, leave the window of Safari alone. If the Mac asks whether Chrome can do something, allow it and start the script again, because Safari gets no clicks in the meantime. With `chrome`, `edge` or `firefox` instead of `safari`, it works on any computer, and downloads the versions that are missing.

### What to check by hand

The script uses a microphone and a camera that do not exist, and it never shares a real screen or window. It also cannot tell what the map looks like: Safari on the Macs of GitHub shows videos, but nothing else. Do this with two people or two computers, once in each of the four browsers:

1. Sign in on a new profile, or after deleting the data of the page. The browser asks for the microphone and the camera, and the lounge explains what to do after a no. The map, everyone on it and all text and buttons show.
2. Talk to each other with real microphones. The voice is clear, gets quieter with distance, and there is no echo without headphones.
3. Change the microphone, the speaker and the camera in the settings during a conversation.
4. Share a whole screen and then a window with the browser's own list. Small text is easy to read on the other side. Stop the share with the button of the browser.

Then, in any order:

- Open the address on a phone and on a tablet. A short page says that the lounge needs a computer, and it is readable without zooming. Whoever is in the lounge with the same account stays there.
- Open the address while signed in, on a connection with 20 Mbit/s and with an empty cache. You stand in the lounge within 5 seconds. In Chrome, the network tab of the developer tools can limit the speed with a profile of your own. `cargo test` checks this too, but without the way to the real server.

## Release the desktop app

The desktop app shows the web app from `https://lounge.twominal.net`, so changes to the interface reach it with an update of the server. A release is only needed for changes in the `desktop` folder.

1. Raise `version` in `desktop/Cargo.toml`, run `cargo check` in that folder, which copies it to `Cargo.lock`, and commit both.

2. Push a tag with the same version:

   ```sh
   git tag desktop-v0.2.0
   git push origin main desktop-v0.2.0
   ```

   GitHub builds the app for macOS and Windows, which takes a while, and puts it into a draft on the [releases page](https://github.com/two-net/twominal-lounge/releases). If one of the two fails, run it again from the Actions page.

3. Try the draft on a Mac and on Windows. In the Terminal on a Mac:

   ```sh
   gh release download desktop-v0.2.0 --repo two-net/twominal-lounge --pattern '*.app.tar.gz'
   tar -xzf twominal-lounge-darwin-universal.app.tar.gz
   open 'Twominal Lounge.app'
   ```

   In PowerShell on Windows:

   ```powershell
   gh release download desktop-v0.2.0 --repo two-net/twominal-lounge --pattern '*.exe'
   ./twominal-lounge-windows-x64-setup.exe
   ```

4. Update the server first if it is older than the release. The splash screen of the app waits until the web app says that it is ready, and an old one never does. It would stay for 10 seconds at every launch.

5. Publish the draft, and leave **Set as the latest release** on. From then on, everyone gets this version at the next launch. There is no way back to an older version, so a mistake needs a release with a higher one.

People install the app with one line, which the text of each release has too. On macOS 26 or later:

```sh
curl -fsSL https://raw.githubusercontent.com/two-net/twominal-lounge/main/desktop/install.sh | sh
```

On Windows 10 (version 2004) or later, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/two-net/twominal-lounge/main/desktop/install.ps1 | iex
```

The app is not signed by a developer that Apple or Microsoft knows. This is why there are scripts: the systems warn about such an app if a browser has downloaded it, or refuse to open it. Windows 11 refuses in any case while Smart App Control is on.

### The keys of the desktop app

| File | What it is for | Secret on GitHub |
|---|---|---|
| `twominal-lounge.key` | Signs the updates | `DESKTOP_UPDATE_KEY` |
| `twominal-lounge.p12` | Signs the app on macOS, so that updates keep the permissions for the microphone, the camera and the push-to-talk key | `DESKTOP_CERTIFICATE`, in Base64 |
| `twominal-lounge.password` | Opens both | `DESKTOP_KEY_PASSWORD` |

They were made in `~/.tauri` on the computer of whoever set this up. **Keep a copy in a safe place, because nobody can read them back from GitHub.** Installed apps only accept updates that are signed with the first one. Without it, everyone has to install the app again by hand. Whoever has it and can publish releases can run anything on the computers of all users.

## Read the log

The system's journal keeps the log, also after an update has replaced a container:

```sh
sudo journalctl -t twominal-lounge-lounge-1
sudo journalctl -t twominal-lounge-lounge-1 --since yesterday --grep ERROR
```

The log has the starts, the migrations, the errors and what admins have done, each with its time in UTC. It never contains passwords, recovery codes, sign-in tokens or message text.

Each action of an admin is one line with both usernames, such as `Admin two has banned bob until 2026-08-01T12:00:00Z`. This shows all of them, or only those about one person:

```sh
sudo journalctl -t twominal-lounge-lounge-1 --grep 'Admin \S+ has'
sudo journalctl -t twominal-lounge-lounge-1 --grep 'Admin \S+ has .*\bbob\b'
```

For the other two containers, use `twominal-lounge-database-1` and `twominal-lounge-backup-1`.

## Check the backups

A backup is made 10 minutes after the `backup` container starts, and then once a day. After a failure, it tries again 10 minutes later.

```sh
docker compose ps
ls -l backups
```

`backup` is shown as `unhealthy` when there is no backup from the last 25 hours. Nothing sends a message about that, so look from time to time.

- **The backups are on the same server as the database.** They help after a mistake or a bad update, but not when the server is lost. Copy the `backups` folder to another place to be safe from that too.
- Backups are deleted after 14 days. Until then, they still hold accounts and messages that have been deleted from the lounge.
- They contain everything that users wrote, so only root can read them.

## Restore a backup

On a **clean server**, follow steps 1 to 3 of the set-up, and copy the backup into `backups` with `sudo cp`.

On a **server that still has the old database**, stop the service and set that database aside:

```sh
docker compose stop lounge
docker compose exec backup psql --dbname=postgres --command='ALTER DATABASE twominal_lounge RENAME TO twominal_lounge_old'
```

Then, on either server, restore the backup and start the service. Use the program version that made the backup, or a later one:

```sh
docker compose exec backup createdb --owner=lounge twominal_lounge
docker compose exec backup pg_restore --dbname=twominal_lounge --no-owner --role=lounge --exit-on-error /backups/NAME.dump
docker compose up -d --build
docker compose logs lounge
```

The last line of the log says `Twominal Lounge is ready`. Everything that happened after the backup is gone, and accounts that were deleted after it are back.

Once all is well, delete the database that you set aside:

```sh
docker compose exec backup dropdb twominal_lounge_old
```

## Measure the uptime

The service has to be up for 99% of each month, which allows about 7 hours for updates and faults.

`/health` answers with status 200 while the service and its database work, and with 503 while the database does not answer. Let a monitor outside this server open it, because only that also notices when the server, its network or its https address fails:

1. Create an account with a monitoring service, such as UptimeRobot.
2. Add a monitor for `https://YOUR-ADDRESS/health` that checks at least every 5 minutes and expects status 200.
3. At the end of each month, compare its uptime for the last 30 days with 99%.
