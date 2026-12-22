//! Talks to others as apps do, with a real WebRTC connection through the network, and
//! checks who receives anything.

mod service;
mod support;

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_of_any_kind, next_with_voice};
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::media::{Direction, MediaKind, Mid};
use str0m::net::{Protocol, Receive, TcpType};
use str0m::rtp::{ExtensionValues, RtpWrite};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpStream, UdpSocket};
use tokio::task::JoinHandle;
use tokio::time::{sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use twominal_lounge::models::Block;

/// How long a step takes.
const STEP: Duration = Duration::from_millis(200);

const SECOND: Duration = Duration::from_secs(1);

/// How often browsers send a packet with voice.
const PACKET_TIME: Duration = Duration::from_millis(20);

/// Long enough for everything that is on its way.
const MOMENT: Duration = Duration::from_millis(300);

/// A way to the service.
enum Socket {
    Udp(UdpSocket),
    Tcp(OwnedWriteHalf, tokio::sync::mpsc::Receiver<Vec<u8>>),
}

impl Socket {
    async fn send(&mut self, packet: &[u8], to: SocketAddr) {
        match self {
            Self::Udp(socket) => {
                socket.send_to(packet, to).await.unwrap();
            }
            Self::Tcp(writer, _) => {
                let length = (packet.len() as u16).to_be_bytes();
                let _ = writer.write_all(&[&length[..], packet].concat()).await;
            }
        }
    }

    async fn receive(&mut self) -> Vec<u8> {
        match self {
            Self::Udp(socket) => {
                let mut packet = vec![0; 2000];
                let length = socket.recv(&mut packet).await.unwrap();
                packet.truncate(length);
                packet
            }
            Self::Tcp(_, packets) => match packets.recv().await {
                Some(packet) => packet,
                None => std::future::pending().await,
            },
        }
    }
}

/// Reading a packet must not stop in the middle, so this happens on its own.
fn read_all(mut reader: OwnedReadHalf) -> tokio::sync::mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = tokio::sync::mpsc::channel(100);
    tokio::spawn(async move {
        while let Ok(length) = reader.read_u16().await {
            let mut packet = vec![0; length.into()];
            if reader.read_exact(&mut packet).await.is_err() || sender.send(packet).await.is_err() {
                break;
            }
        }
    });
    receiver
}

/// What someone has heard, counted for each slot, and what came through the network.
#[derive(Debug, Clone, Default)]
struct Heard {
    is_connected: bool,
    /// How many packets there were from each voice, by slot and by what was said.
    voices: HashMap<(usize, u8), usize>,
    /// The largest gap between two numbers in a slot.
    largest_gap: u64,
    /// Every packet with voice, also if it could not be read.
    voice_packets: usize,
    /// How long the latest voice has been on its way.
    delay: Duration,
}

/// The voice part of an app. What it sends is one byte, so that others can tell who it was,
/// and then when that was.
struct Talker {
    state: tokio::sync::watch::Receiver<Heard>,
    /// Whether to send, and how loud.
    microphone: tokio::sync::watch::Sender<Option<i8>>,
    task: JoinHandle<()>,
}

impl Drop for Talker {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// All tests use this to measure the time that a packet takes.
fn clock() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

impl Talker {
    /// Connects as an app does, with a line for the microphone and one for each slot.
    async fn open(app: &mut LiveConnection, name: u8, slots: usize, proto: Protocol) -> Self {
        let mut rtc = Rtc::builder()
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            .build(Instant::now());
        let mut change = rtc.sdp_api();
        let mut add = |direction| change.add_media(MediaKind::Audio, direction, None, None, None);
        let microphone = add(Direction::SendOnly);
        let slots: Vec<Mid> = (0..slots).map(|_| add(Direction::RecvOnly)).collect();
        let (offer, pending) = change.apply().unwrap();

        let offer = json!({ "type": "open_voice", "offer": offer.to_sdp_string() });
        send(app, offer).await;
        let answer = loop {
            let message = next_of_any_kind(app).await;
            if message["type"] == "voice_answer" {
                break message["answer"].as_str().unwrap().to_owned();
            }
        };
        let (state, receiver) = tokio::sync::watch::channel(Heard::default());
        let (sender, level) = tokio::sync::watch::channel(None);
        let line = Line {
            name,
            microphone,
            slots,
            level,
            state,
        };
        Self {
            state: receiver,
            microphone: sender,
            task: tokio::spawn(line.run(rtc, pending, answer, proto)),
        }
    }

    async fn connected(&mut self) {
        let is_connected = self.state.wait_for(|heard| heard.is_connected);
        timeout(5 * SECOND, is_connected).await.unwrap().unwrap();
    }

    fn talk(&self) {
        self.microphone.send_replace(Some(-20));
    }

    fn mute(&self) {
        self.microphone.send_replace(None);
    }

    fn heard(&self) -> Heard {
        self.state.borrow().clone()
    }

    /// What arrives from now on in a while.
    async fn listen(&self) -> Heard {
        let before = self.heard();
        sleep(25 * PACKET_TIME).await;
        let mut heard = self.heard();
        heard.voice_packets -= before.voice_packets;
        for (voice, count) in before.voices {
            *heard.voices.get_mut(&voice).unwrap() -= count;
        }
        heard.voices.retain(|_, count| *count > 0);
        heard
    }
}

/// What a [`Talker`] does on its own.
struct Line {
    name: u8,
    microphone: Mid,
    slots: Vec<Mid>,
    level: tokio::sync::watch::Receiver<Option<i8>>,
    state: tokio::sync::watch::Sender<Heard>,
}

impl Line {
    async fn run(
        mut self,
        mut rtc: Rtc,
        pending: SdpPendingOffer,
        answer: String,
        proto: Protocol,
    ) {
        // Take the address out of the answer, and offer only the way that is wanted.
        let wanted = if proto == Protocol::Tcp { "tcp" } else { "udp" };
        let is_wanted = |line: &&str| {
            !line.starts_with("a=candidate:")
                || line.to_lowercase().contains(&format!(" {wanted} "))
        };
        let candidates = answer
            .lines()
            .filter(|line| line.starts_with("a=candidate:"));
        assert_eq!(candidates.clone().count(), 2, "{answer}");
        let candidate = candidates.clone().find(is_wanted).unwrap();
        let parts: Vec<_> = candidate.split(' ').collect();
        let service = SocketAddr::new(parts[4].parse().unwrap(), parts[5].parse().unwrap());
        let answer: Vec<_> = answer.lines().filter(is_wanted).collect();
        let answer = SdpAnswer::from_sdp_string(&(answer.join("\r\n") + "\r\n")).unwrap();

        let (mut socket, own) = if proto == Protocol::Tcp {
            let stream = TcpStream::connect(service).await.unwrap();
            let own = stream.local_addr().unwrap();
            let (reader, writer) = stream.into_split();
            (Socket::Tcp(writer, read_all(reader)), own)
        } else {
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let own = socket.local_addr().unwrap();
            (Socket::Udp(socket), own)
        };
        let candidate = if proto == Protocol::Tcp {
            let candidate = Candidate::builder().tcp().host(own);
            candidate.tcptype(TcpType::Active).build().unwrap()
        } else {
            Candidate::host(own, "udp").unwrap()
        };
        rtc.add_local_candidate(candidate);
        rtc.sdp_api().accept_answer(pending, answer).unwrap();

        let mut last_numbers: HashMap<Mid, u64> = HashMap::new();
        // Close to where the number in the packets starts again from 0.
        let mut number = 65_500;
        let mut next_packet = tokio::time::Instant::now();
        loop {
            let next = loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(next) => break next,
                    Output::Transmit(packet) => {
                        socket.send(&packet.contents, packet.destination).await;
                    }
                    Output::Event(Event::Connected) => {
                        self.state.send_modify(|heard| heard.is_connected = true);
                    }
                    Output::Event(Event::RtpPacket(packet)) => {
                        let mid = rtc
                            .direct_api()
                            .stream_rx(&packet.header.ssrc)
                            .unwrap()
                            .mid();
                        let slot = self.slots.iter().position(|slot| *slot == mid).unwrap();
                        let last = last_numbers.insert(mid, *packet.seq_no);
                        let gap = last.map_or(1, |last| *packet.seq_no - last);
                        let said_at = packet.payload[1..].try_into().unwrap();
                        let said_at = Duration::from_micros(u64::from_be_bytes(said_at));
                        self.state.send_modify(|heard| {
                            *heard.voices.entry((slot, packet.payload[0])).or_default() += 1;
                            heard.largest_gap = heard.largest_gap.max(gap);
                            heard.delay = clock() - said_at;
                        });
                    }
                    Output::Event(_) => {}
                }
            };
            let level = *self.level.borrow_and_update();
            tokio::select! {
                Ok(()) = self.level.changed() => {}
                packet = socket.receive() => {
                    // Voice is the only kind that starts with these bits, apart from reports
                    // about it (RFC 5761).
                    let is_voice = packet[0] >> 6 == 2 && !(192..224).contains(&packet[1]);
                    if is_voice {
                        self.state.send_modify(|heard| heard.voice_packets += 1);
                    }
                    let contents = packet.as_slice().try_into().unwrap();
                    let receive = Receive { proto, source: service, destination: own, contents };
                    rtc.handle_input(Input::Receive(Instant::now(), receive)).unwrap();
                }
                () = sleep_until(next.into()) => {
                    rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
                }
                () = sleep_until(next_packet), if level.is_some() && rtc.is_connected() => {
                    next_packet = next_packet.max(tokio::time::Instant::now() - PACKET_TIME);
                    next_packet += PACKET_TIME;
                    number += 1;
                    let media = rtc.media(self.microphone).unwrap();
                    let format = media.remote_pts()[0];
                    let said_at = clock().as_micros() as u64;
                    let payload = [&[self.name], &said_at.to_be_bytes()[..]].concat();
                    let level = ExtensionValues {
                        audio_level: level,
                        voice_activity: Some(true),
                        ..Default::default()
                    };
                    let time = (number as u32).wrapping_mul(960);
                    let write = RtpWrite::new(format, number.into(), time, Instant::now(), payload);
                    let mut api = rtc.direct_api();
                    let stream = api.stream_tx_by_mid(self.microphone, None).unwrap();
                    stream.write_rtp(write.ext_vals(level));
                }
            }
        }
    }
}

async fn send(app: &mut LiveConnection, message: Value) {
    let message = Message::text(message.to_string());
    app.send(message).await.unwrap();
}

/// Someone in the lounge, with their app.
struct User {
    app: LiveConnection,
    x: i64,
    y: i64,
    voice: Talker,
}

impl User {
    async fn enter(service: &Service, name: u8, proto: Protocol) -> Self {
        let username = format!("user_{}", char::from(name));
        let cookie = service.new_user(&username).await;
        Self::enter_from(service, &cookie, name, proto).await
    }

    async fn enter_from(service: &Service, cookie: &str, name: u8, proto: Protocol) -> Self {
        let (mut app, _) = service.connect(cookie).await;
        let welcome = next_of_any_kind(&mut app).await;
        let people = welcome["people"].as_array().unwrap();
        let user = people.iter().find(|p| p["username"] == welcome["username"]);
        let tile = |axis| user.unwrap()[axis].as_i64().unwrap();
        let (x, y) = (tile("x"), tile("y"));
        let slots = welcome["settings"]["voice"]["slots"].as_u64().unwrap();
        let mut voice = Talker::open(&mut app, name, slots as usize, proto).await;
        voice.connected().await;
        Self { app, x, y, voice }
    }

    /// Walks in a straight line.
    async fn walk(&mut self, x: i64, y: i64) {
        while (self.x, self.y) != (x, y) {
            self.x += (x - self.x).signum();
            self.y += (y - self.y).signum();
            let step = json!({
                "type": "move", "x": self.x, "y": self.y, "facing": "up", "put_backs": 0,
            });
            send(&mut self.app, step).await;
            sleep(STEP * 3 / 2).await;
        }
    }

    /// The names of those who the app was told last that the user is connected to, with
    /// their slots.
    async fn connected(&mut self) -> Vec<(u8, usize)> {
        let mut latest = Vec::new();
        while let Ok(message) = timeout(MOMENT, next_with_voice(&mut self.app)).await {
            assert_ne!(message["type"], "put_back", "{message}");
            if message["type"] == "connected" {
                latest = message["people"].as_array().unwrap().clone();
            }
        }
        let name = |person: &Value| {
            let username = person["username"].as_str().unwrap();
            let slot = person["slot"].as_u64().unwrap();
            (*username.as_bytes().last().unwrap(), slot as usize)
        };
        latest.iter().map(name).collect()
    }
}

/// Two people meet at the entrance, talk, and walk apart.
async fn meet_and_part(service: &Service, proto: Protocol) {
    // Whoever signs up third arrives 6 tiles away from the first one, which is too far.
    let mut one = User::enter(service, b'1', proto).await;
    let mut two = User::enter(service, b'2', proto).await;
    let far = User::enter(service, b'3', proto).await;
    assert_eq!(
        (two.x - one.x, far.x - one.x),
        (3, 6),
        "the entrance is different"
    );
    one.voice.talk();
    let connected = one.connected().await;
    assert_eq!(connected, [(b'2', 0)]);

    let heard = two.voice.listen().await;
    let count = heard.voices[&(0, b'1')];
    assert!((20..=30).contains(&count), "{heard:?}");
    assert_eq!(heard.largest_gap, 1);
    // The relay itself hardly takes any time (PRF-2).
    assert!(heard.delay < Duration::from_millis(50), "{heard:?}");
    // Nothing at all is sent to someone who is not connected (SEC-3), or back to the user.
    assert_eq!(far.voice.heard().voice_packets, 0);
    assert_eq!(one.voice.heard().voice_packets, 0);

    // Both can talk at the same time.
    two.voice.talk();
    let heard = one.voice.listen().await;
    assert_eq!(heard.voices.len(), 1);
    assert!(heard.voices[&(0, b'2')] >= 20, "{heard:?}");
    // The second one is between the others, and hears both.
    far.voice.talk();
    let heard = two.voice.listen().await;
    assert!(heard.voices[&(1, b'3')] >= 20, "{heard:?}");
    assert!(heard.voices[&(0, b'1')] >= 20, "{heard:?}");
    let heard = far.voice.listen().await;
    assert_eq!(heard.voices.keys().collect::<Vec<_>>(), [&(0, b'2')]);
    far.voice.mute();

    // The first one walks out of range.
    let (x, y) = (one.x, one.y);
    one.walk(x, y - 5).await;
    assert!(two.voice.listen().await.voices.contains_key(&(0, b'1')));
    one.walk(x, y - 6).await;
    sleep(MOMENT).await;
    for user in [&one, &two] {
        let heard = user.voice.listen().await;
        assert_eq!(heard.voice_packets, 0, "{heard:?}");
    }
    let (one_connected, two_connected) = tokio::join!(one.connected(), two.connected());
    assert_eq!(one_connected, []);
    assert_eq!(two_connected, [(b'3', 1)]);

    // They meet again, and what was said in between is lost.
    one.walk(x, y - 4).await;
    sleep(MOMENT).await;
    let heard = two.voice.listen().await;
    assert!(heard.voices[&(2, b'1')] >= 20, "{heard:?}");
    assert_eq!(heard.largest_gap, 1);

    // Nobody hears someone who has left, or who has muted the microphone.
    two.voice.mute();
    sleep(MOMENT).await;
    assert_eq!(one.voice.listen().await.voice_packets, 0);
    drop(one.app);
    sleep(MOMENT).await;
    assert_eq!(two.voice.listen().await.voice_packets, 0);
}

const CONFIG: &str = "voice.max_people = 5";

#[tokio::test]
async fn people_talk_while_they_are_near_each_other() {
    let service = Service::start("voice_udp", CONFIG).await;
    meet_and_part(&service, Protocol::Udp).await;
}

#[tokio::test]
async fn people_talk_from_a_network_that_only_lets_tcp_through() {
    let service = Service::start("voice_tcp", CONFIG).await;
    meet_and_part(&service, Protocol::Tcp).await;
}

#[tokio::test]
async fn a_wall_and_a_block_keep_voices_out() {
    let service = Service::start("voice_wall", CONFIG).await;
    let blocker = service.new_user("user_1").await;
    let blocked = service.new_user("user_2").await;
    let mut db = service.db.clone();
    toasty::create!(Block {
        blocker_id: 1,
        blocked_id: 2,
    })
    .exec(&mut db)
    .await
    .unwrap();
    let mut one = User::enter_from(&service, &blocker, b'1', Protocol::Udp).await;
    let mut two = User::enter_from(&service, &blocked, b'2', Protocol::Udp).await;
    let mut three = User::enter(&service, b'3', Protocol::Udp).await;
    for user in [&one, &two, &three] {
        user.voice.talk();
    }
    assert_eq!(one.connected().await, []);
    assert_eq!(two.connected().await, [(b'3', 0)]);
    assert_eq!(one.voice.listen().await.voice_packets, 0);
    let heard = two.voice.listen().await;
    assert!(!heard.voices.keys().any(|&(_, name)| name == b'1'));

    // Meeting room 7 begins at 38, and its wall is at 37. The entrance is in front of it,
    // with the third one in between.
    three.walk(33, 32).await;
    three.walk(36, 32).await;
    two.walk(29, 32).await;
    two.walk(29, 26).await;
    two.walk(41, 26).await;
    two.walk(41, 29).await;
    two.walk(38, 29).await;
    two.walk(38, 30).await;
    // 2 tiles apart, but on both sides of the wall.
    assert_eq!((three.x, three.y, two.x, two.y), (36, 32, 38, 30));
    sleep(MOMENT).await;
    assert_eq!(two.voice.listen().await.voice_packets, 0);
    assert_eq!(three.voice.listen().await.voice_packets, 0);
    assert_eq!(two.connected().await, []);
    assert_eq!(three.connected().await, []);
}

#[tokio::test]
async fn a_new_connection_replaces_the_last_one() {
    let service = Service::start("voice_again", CONFIG).await;
    let mut one = User::enter(&service, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    two.voice.talk();
    assert!(one.voice.listen().await.voice_packets >= 20);

    // The app has lost its connection, and makes a new one.
    let last = std::mem::replace(
        &mut one.voice,
        Talker::open(&mut one.app, b'1', 4, Protocol::Tcp).await,
    );
    one.voice.connected().await;
    let heard = one.voice.listen().await;
    assert!(heard.voices[&(0, b'2')] >= 20, "{heard:?}");
    assert_eq!(last.listen().await.voice_packets, 0);
}

/// Strangers can send anything to the port for voice.
#[tokio::test]
async fn strangers_cannot_use_the_port_or_stop_it() {
    let service = Service::start("voice_strangers", CONFIG).await;
    let one = User::enter(&service, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Tcp).await;
    two.voice.talk();

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    udp.connect(service.voice).await.unwrap();
    for (kind, length) in (0..=255).zip(
        [0, 1, 11, 12, 13, 19, 20, 21, 100, 1999, 3000]
            .iter()
            .cycle(),
    ) {
        udp.send(&vec![kind; *length]).await.unwrap();
        let mut tcp = TcpStream::connect(service.voice).await.unwrap();
        let length = (*length as u16).to_be_bytes();
        let _ = tcp.write_all(&[&length[..], &[kind; 20]].concat()).await;
        if usize::from(kind) % 16 == 0 && length[1] == 20 {
            // The service hangs up.
            let end = timeout(SECOND, tcp.read(&mut [0; 10])).await.unwrap();
            assert!(matches!(end, Ok(0)) || end.is_err_and(|e| e.kind() != ErrorKind::TimedOut));
        }
    }
    let answer = timeout(MOMENT, udp.recv(&mut [0; 10])).await;
    assert!(answer.is_err(), "{answer:?}");

    let heard = one.voice.listen().await;
    assert!(heard.voices[&(0, b'2')] >= 20, "{heard:?}");
}

/// Reads everything until a moment, which also answers the pings of the service. Returns
/// the last status of a user that came.
async fn status_until(app: &mut LiveConnection, username: &str, end: Instant) -> Option<String> {
    let mut status = None;
    while let Ok(message) = tokio::time::timeout_at(end.into(), app.next()).await {
        let Message::Text(text) = message.unwrap().unwrap() else {
            continue;
        };
        let message: Value = serde_json::from_str(&text).unwrap();
        if message["type"] == "person" && message["username"] == username {
            status = Some(message["status"].as_str().unwrap().to_owned());
        }
    }
    status
}

/// Takes just over a minute, which is the shortest time that the config file allows.
#[tokio::test]
async fn nobody_is_away_while_they_talk() {
    let settings = format!("{CONFIG}\npresence.away_minutes = 1");
    let service = Service::start("voice_away", &settings).await;
    let mut talking = User::enter(&service, b'1', Protocol::Udp).await;
    let mut quiet = User::enter(&service, b'2', Protocol::Udp).await;
    talking.voice.talk();
    // This is only noise.
    quiet.voice.microphone.send_replace(Some(-70));

    let end = Instant::now() + 63 * SECOND;
    let (status, quiet_status) = tokio::join!(
        status_until(&mut talking.app, "user_1", end),
        status_until(&mut quiet.app, "user_2", end),
    );
    assert_eq!(status, None);
    assert_eq!(quiet_status.as_deref(), Some("away"));

    // Speech ends it at once.
    quiet.voice.talk();
    let end = Instant::now() + 2 * SECOND;
    let status = status_until(&mut quiet.app, "user_2", end).await;
    assert_eq!(status.as_deref(), Some("available"));
}
