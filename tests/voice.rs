//! Talks to others as apps do, with a real WebRTC connection through the network, and
//! checks who receives anything.

mod service;
mod support;

use std::collections::{BTreeSet, HashMap};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use jiff::{SignedDuration, Timestamp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use service::{LiveConnection, Service, next_of_any_kind, next_with_voice};
use str0m::change::{SdpAnswer, SdpPendingOffer};
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid};
use str0m::net::{Protocol, Receive, TcpType};
use str0m::rtp::{Extension, ExtensionValues, RtpWrite, VideoColorSpace};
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

/// How often the app sends a picture. Each one has two packets here.
const PICTURE_TIME: Duration = Duration::from_millis(66);

/// What every packet with video says about its colors, as Chrome does for pictures that a page has
/// drawn. Without this, whoever sees them would show them too bright.
const COLORS: VideoColorSpace = VideoColorSpace {
    primaries: 1,
    transfer: 1,
    matrix: 1,
    range: 2,
    chroma_siting_horizontal: 0,
    chroma_siting_vertical: 0,
    hdr_metadata: None,
};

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

/// What someone has heard and seen, counted for each slot, and what came through the
/// network.
#[derive(Debug, Clone, Default)]
struct Heard {
    is_connected: bool,
    /// How many packets there were from each voice, by slot and by what was said.
    voices: HashMap<(usize, u8), usize>,
    /// The same for packets with video.
    videos: HashMap<(usize, u8), usize>,
    /// Whose video has begun in which slot, and whether that was with a keyframe.
    video_starts: Vec<(usize, u8, bool)>,
    /// The numbers of all packets with video in each slot.
    video_numbers: HashMap<usize, BTreeSet<u64>>,
    /// How many packets there were from each share, by slot, by who it is from and by whether it
    /// was the sharp one.
    shares: HashMap<(usize, u8, bool), usize>,
    /// Which share has begun in which slot, and whether that was with a keyframe.
    share_starts: Vec<((usize, u8, bool), bool)>,
    /// The numbers of all packets with a share in each slot.
    share_numbers: HashMap<usize, BTreeSet<u64>>,
    /// How many times this app was asked for a keyframe of its camera.
    keyframes_asked: usize,
    /// The same for the sharp picture of its share.
    share_keyframes_asked: usize,
    /// The largest gap between two numbers in a slot for voice.
    largest_gap: u64,
    /// Every packet with voice, video or a share, also if it could not be read.
    packets: usize,
    /// How long each packet with voice has been on its way.
    delays: Vec<Duration>,
    /// How far the time in the latest packet with voice is behind the clock, since the first
    /// one in its slot. Browsers wait that long before they play it.
    lag: Duration,
}

/// What an app does at the moment.
#[derive(Debug, Clone, Copy, Default)]
struct Controls {
    /// Whether to send voice, and how loud.
    microphone: Option<i8>,
    has_camera: bool,
    has_share: bool,
    /// Whether nothing moves in the share. The app then only sends what it is asked for.
    is_share_still: bool,
    /// How much a packet with video has apart from what the tests need.
    video_bytes: usize,
    /// Whether the network loses some of what the app should receive.
    loses_packets: bool,
    /// Whether the app keeps asking for keyframes, which no browser does.
    demands_keyframes: bool,
}

/// The voice and video part of an app. What it says is one byte, so that others can tell who
/// it was, and then when that was. Its video has the same byte after what belongs to VP8, and
/// its shares have another one that says whether this is the sharp one.
struct Talker {
    state: tokio::sync::watch::Receiver<Heard>,
    controls: tokio::sync::watch::Sender<Controls>,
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
    /// Connects as an app does, with a line for the microphone and one for each slot, then the
    /// same for video, and then for shares, of which it sends two.
    async fn open(app: &mut LiveConnection, name: u8, slots: usize, proto: Protocol) -> Self {
        let mut rtc = Rtc::builder()
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(true)
            .set_extension(8, Extension::ColorSpace)
            .build(Instant::now());
        let mut change = rtc.sdp_api();
        let mut add = |kind, own| {
            let mut add = |direction| change.add_media(kind, direction, None, None, None);
            let own: Vec<Mid> = (0..own).map(|_| add(Direction::SendOnly)).collect();
            let slots: Vec<Mid> = (0..slots).map(|_| add(Direction::RecvOnly)).collect();
            (own, slots)
        };
        let (microphone, voices) = add(MediaKind::Audio, 1);
        let (camera, videos) = add(MediaKind::Video, 1);
        let (share, shares) = add(MediaKind::Video, 2);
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
        let (sender, controls) = tokio::sync::watch::channel(Controls::default());
        let line = Line {
            name,
            microphone: microphone[0],
            voices,
            pictures: [camera[0], share[0], share[1]].map(Picture::new),
            videos,
            shares,
            controls,
            state,
        };
        Self {
            state: receiver,
            controls: sender,
            task: tokio::spawn(line.run(rtc, pending, answer, proto)),
        }
    }

    async fn connected(&mut self) {
        let is_connected = self.state.wait_for(|heard| heard.is_connected);
        timeout(5 * SECOND, is_connected).await.unwrap().unwrap();
    }

    fn talk(&self) {
        self.talk_at(-20);
    }

    fn talk_at(&self, level: i8) {
        self.controls.send_modify(|c| c.microphone = Some(level));
    }

    fn mute(&self) {
        self.controls.send_modify(|c| c.microphone = None);
    }

    fn turn_camera(&self, is_on: bool) {
        self.controls.send_modify(|c| c.has_camera = is_on);
    }

    fn turn_share(&self, is_on: bool) {
        self.controls.send_modify(|c| c.has_share = is_on);
    }

    fn heard(&self) -> Heard {
        self.state.borrow().clone()
    }

    /// What arrives from now on in a while.
    async fn listen(&self) -> Heard {
        let before = self.heard();
        sleep(25 * PACKET_TIME).await;
        let mut heard = self.heard();
        heard.packets -= before.packets;
        heard.keyframes_asked -= before.keyframes_asked;
        heard.share_keyframes_asked -= before.share_keyframes_asked;
        heard.video_starts.drain(..before.video_starts.len());
        heard.share_starts.drain(..before.share_starts.len());
        for (from, count) in before.shares {
            *heard.shares.get_mut(&from).unwrap() -= count;
        }
        heard.shares.retain(|_, count| *count > 0);
        for (counts, before) in [
            (&mut heard.voices, before.voices),
            (&mut heard.videos, before.videos),
        ] {
            for (from, count) in before {
                *counts.get_mut(&from).unwrap() -= count;
            }
            counts.retain(|_, count| *count > 0);
        }
        heard
    }
}

/// What a [`Talker`] does on its own.
struct Line {
    name: u8,
    microphone: Mid,
    voices: Vec<Mid>,
    /// The camera, the sharp share and the small one.
    pictures: [Picture; 3],
    videos: Vec<Mid>,
    shares: Vec<Mid>,
    controls: tokio::sync::watch::Receiver<Controls>,
    state: tokio::sync::watch::Sender<Heard>,
}

/// A line on which an app sends pictures.
struct Picture {
    mid: Mid,
    /// The number of the last packet, close to where it starts again from 0.
    number: u32,
    /// Only the first picture is a keyframe, until someone asks for another one.
    is_keyframe: bool,
}

impl Picture {
    fn new(mid: Mid) -> Self {
        Self {
            mid,
            number: 65_500,
            is_keyframe: true,
        }
    }

    /// Sends the next picture in two packets.
    fn send(&mut self, rtc: &mut Rtc, contents: &[u8]) {
        let format = rtc.media(self.mid).unwrap().remote_pts()[0];
        let time = (self.number / 2).wrapping_mul(6000);
        // Whether a picture begins here (RFC 7741)
        for descriptor in [0x10, 0] {
            self.number += 1;
            // The last bit says that this is not a keyframe.
            let header = [descriptor, u8::from(!self.is_keyframe)];
            let payload = [&header, contents].concat();
            let number = u64::from(self.number).into();
            let write = RtpWrite::new(format, number, time, Instant::now(), payload);
            let colors = ExtensionValues {
                color_space: Some(COLORS),
                ..Default::default()
            };
            let write = write
                .marker(descriptor == 0)
                .nackable(true)
                .ext_vals(colors);
            let mut api = rtc.direct_api();
            let stream = api.stream_tx_by_mid(self.mid, None).unwrap();
            stream.write_rtp(write);
        }
        self.is_keyframe = false;
    }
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
        let mut first_times = HashMap::new();
        // Close to where the number in the packets starts again from 0. The time in them comes
        // from the number, so it stands still while the user is muted, as in some browsers.
        let mut number = 65_500;
        let mut next_packet = tokio::time::Instant::now();
        let mut next_picture = next_packet;
        // Who is in each slot for video, and which share is in each one for those.
        let mut seen = HashMap::new();
        let mut seen_shares = HashMap::new();
        let mut arrived = 0;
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
                    Output::Event(Event::KeyframeRequest(request)) => {
                        let mut pictures = self.pictures.iter_mut();
                        let asked = pictures.position(|picture| {
                            let is_asked = picture.mid == request.mid;
                            picture.is_keyframe |= is_asked;
                            is_asked
                        });
                        self.state.send_modify(|heard| match asked.unwrap() {
                            0 => heard.keyframes_asked += 1,
                            1 => heard.share_keyframes_asked += 1,
                            _ => {}
                        });
                    }
                    Output::Event(Event::RtpPacket(packet)) => {
                        let mut api = rtc.direct_api();
                        let stream = api.stream_rx(&packet.header.ssrc).unwrap();
                        let mid = stream.mid();
                        if let Some(slot) = self.videos.iter().position(|slot| *slot == mid) {
                            if self.controls.borrow().demands_keyframes {
                                stream.request_keyframe(KeyframeRequestKind::Pli);
                            }
                            let [descriptor, header, name, ..] = *packet.payload else {
                                panic!("{packet:?}");
                            };
                            // A picture ends with its last packet, and only there.
                            assert_eq!(packet.header.marker, descriptor == 0);
                            assert_eq!(packet.header.ext_vals.color_space, Some(COLORS));
                            let is_new = seen.insert(slot, name) != Some(name);
                            self.state.send_modify(|heard| {
                                *heard.videos.entry((slot, name)).or_default() += 1;
                                let numbers = heard.video_numbers.entry(slot).or_default();
                                assert!(numbers.insert(*packet.seq_no), "{packet:?}");
                                if is_new {
                                    let is_keyframe = (descriptor, header) == (0x10, 0);
                                    heard.video_starts.push((slot, name, is_keyframe));
                                }
                            });
                            continue;
                        }
                        if let Some(slot) = self.shares.iter().position(|slot| *slot == mid) {
                            if self.controls.borrow().demands_keyframes {
                                stream.request_keyframe(KeyframeRequestKind::Pli);
                            }
                            let [descriptor, header, name, is_sharp] = *packet.payload else {
                                panic!("{packet:?}");
                            };
                            assert_eq!(packet.header.marker, descriptor == 0);
                            assert_eq!(packet.header.ext_vals.color_space, Some(COLORS));
                            let share = (slot, name, is_sharp == 1);
                            let is_new = seen_shares.insert(slot, share) != Some(share);
                            self.state.send_modify(|heard| {
                                *heard.shares.entry(share).or_default() += 1;
                                let numbers = heard.share_numbers.entry(slot).or_default();
                                assert!(numbers.insert(*packet.seq_no), "{packet:?}");
                                if is_new {
                                    let is_keyframe = (descriptor, header) == (0x10, 0);
                                    heard.share_starts.push((share, is_keyframe));
                                }
                            });
                            continue;
                        }
                        let slot = self.voices.iter().position(|slot| *slot == mid).unwrap();
                        let last = last_numbers.insert(mid, *packet.seq_no);
                        let gap = last.map_or(1, |last| *packet.seq_no - last);
                        let said_at = packet.payload[1..].try_into().unwrap();
                        let said_at = Duration::from_micros(u64::from_be_bytes(said_at));
                        let time = packet.header.timestamp;
                        let (start, first_time) =
                            *first_times.entry(mid).or_insert((clock(), time));
                        let ms = time.wrapping_sub(first_time) / 48;
                        let passed = Duration::from_millis(ms.into());
                        let lag = (clock() - start).saturating_sub(passed);
                        self.state.send_modify(|heard| {
                            *heard.voices.entry((slot, packet.payload[0])).or_default() += 1;
                            heard.largest_gap = heard.largest_gap.max(gap);
                            heard.delays.push(clock() - said_at);
                            heard.lag = lag;
                        });
                    }
                    Output::Event(_) => {}
                }
            };
            let controls = *self.controls.borrow_and_update();
            let is_connected = rtc.is_connected();
            tokio::select! {
                Ok(()) = self.controls.changed() => {}
                packet = socket.receive() => {
                    // Voice and video are the only kinds that start with these bits, apart
                    // from reports about them (RFC 5761).
                    let is_media = packet[0] >> 6 == 2 && !(192..224).contains(&packet[1]);
                    if is_media {
                        self.state.send_modify(|heard| heard.packets += 1);
                        arrived += 1;
                        if controls.loses_packets && arrived % 10 == 0 {
                            continue;
                        }
                    }
                    let contents = packet.as_slice().try_into().unwrap();
                    let receive = Receive { proto, source: service, destination: own, contents };
                    rtc.handle_input(Input::Receive(Instant::now(), receive)).unwrap();
                }
                () = sleep_until(next.into()) => {
                    rtc.handle_input(Input::Timeout(Instant::now())).unwrap();
                }
                () = sleep_until(next_picture),
                    if (controls.has_camera || controls.has_share) && is_connected =>
                {
                    next_picture = next_picture.max(tokio::time::Instant::now() - PICTURE_TIME);
                    next_picture += PICTURE_TIME;
                    let [camera, share, small_share] = &mut self.pictures;
                    if controls.has_camera {
                        let mut contents = vec![self.name];
                        contents.resize(1 + controls.video_bytes, 0);
                        camera.send(&mut rtc, &contents);
                    }
                    for (picture, is_sharp) in [(share, 1), (small_share, 0)] {
                        if controls.has_share && (picture.is_keyframe || !controls.is_share_still) {
                            picture.send(&mut rtc, &[self.name, is_sharp]);
                        }
                    }
                }
                () = sleep_until(next_packet), if controls.microphone.is_some() && is_connected => {
                    next_packet = next_packet.max(tokio::time::Instant::now() - PACKET_TIME);
                    next_packet += PACKET_TIME;
                    number += 1;
                    let media = rtc.media(self.microphone).unwrap();
                    let format = media.remote_pts()[0];
                    let said_at = clock().as_micros() as u64;
                    let payload = [&[self.name], &said_at.to_be_bytes()[..]].concat();
                    let level = ExtensionValues {
                        audio_level: controls.microphone,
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
        let latest = self.latest_connected().await;
        latest.iter().map(name_and_slot).collect()
    }

    /// The names of those among them who have the camera on.
    async fn cameras(&mut self) -> Vec<u8> {
        let latest = self.latest_connected().await;
        let cameras = latest.iter().filter(|person| person["has_camera"] == true);
        cameras.map(|person| name_and_slot(person).0).collect()
    }

    /// Turns the camera on or off, and tells the service about it.
    async fn turn_camera(&mut self, is_on: bool) {
        send(&mut self.app, json!({ "type": "camera", "is_on": is_on })).await;
        self.voice.turn_camera(is_on);
    }

    /// The names of those among them who share something, with their slots.
    async fn sharers(&mut self) -> Vec<(u8, usize)> {
        let latest = self.latest_connected().await;
        let sharers = latest.iter().filter(|person| person["has_share"] == true);
        sharers.map(name_and_slot).collect()
    }

    /// Begins or ends a share, and tells the service about it.
    async fn turn_share(&mut self, is_on: bool) {
        send(&mut self.app, json!({ "type": "share", "is_on": is_on })).await;
        self.voice.turn_share(is_on);
    }

    /// Makes the share of someone the large one.
    async fn enlarge(&mut self, name: u8) {
        let username = format!("user_{}", char::from(name));
        send(
            &mut self.app,
            json!({ "type": "enlarge", "username": username }),
        )
        .await;
    }

    async fn latest_connected(&mut self) -> Vec<Value> {
        let mut latest = Vec::new();
        while let Ok(message) = timeout(MOMENT, next_with_voice(&mut self.app)).await {
            assert_ne!(message["type"], "put_back", "{message}");
            if message["type"] == "connected" {
                latest = message["people"].as_array().unwrap().clone();
            }
        }
        latest
    }
}

fn name_and_slot(person: &Value) -> (u8, usize) {
    let username = person["username"].as_str().unwrap();
    let slot = person["slot"].as_u64().unwrap();
    (*username.as_bytes().last().unwrap(), slot as usize)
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
    let delay = heard.delays.last().unwrap();
    assert!(*delay < Duration::from_millis(50), "{heard:?}");
    // Nothing at all is sent to someone who is not connected (SEC-3), or back to the user.
    assert_eq!(far.voice.heard().packets, 0);
    assert_eq!(one.voice.heard().packets, 0);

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
        assert_eq!(heard.packets, 0, "{heard:?}");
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
    assert_eq!(one.voice.listen().await.packets, 0);
    drop(one.app);
    sleep(MOMENT).await;
    assert_eq!(two.voice.listen().await.packets, 0);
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
async fn nobody_is_heard_late_after_they_were_muted() {
    let service = Service::start("voice_muted", CONFIG).await;
    let one = User::enter(&service, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    for _ in 0..2 {
        one.voice.talk();
        let heard = two.voice.listen().await;
        assert!(heard.voices[&(0, b'1')] >= 20, "{heard:?}");
        assert_eq!(heard.largest_gap, 1);
        assert!(heard.lag < Duration::from_millis(100), "{heard:?}");
        one.voice.mute();
        sleep(SECOND).await;
    }
}

/// Mutes someone for ten minutes, or ends that, as an admin does.
async fn set_mute(service: &Service, admin: &str, username: &str, is_muted: bool) {
    let headers = [("content-type", "application/json"), ("cookie", admin)];
    let length = match is_muted {
        true => json!({ "minutes": 10 }),
        false => json!("over"),
    };
    let mute = json!({ "username": username, "length": length });
    let response = service
        .post("/admin/mute", &headers, mute.to_string())
        .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn nobody_hears_someone_who_an_admin_has_muted() {
    let service = Service::start("voice_admin_mute", "").await;
    let admin = service.new_user("user_a").await;
    let settings = format!("admins = ['user_a']\n{CONFIG}");
    let service = service.restart_with(&settings).await;
    let cookie = service.new_user("user_1").await;
    let mut one = User::enter_from(&service, &cookie, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    // Their app does not have to take part in it.
    one.voice.talk();
    one.turn_camera(true).await;
    assert!(two.voice.listen().await.voices[&(0, b'1')] >= 20);

    set_mute(&service, &admin, "user_1", true).await;
    // What was sent before that can still be on its way.
    sleep(MOMENT / 4).await;
    let heard = two.voice.listen().await;
    assert!(heard.voices.is_empty(), "{heard:?}");
    // It is only about the voice.
    assert!(heard.videos.keys().any(|key| key.1 == b'1'), "{heard:?}");

    // Neither a new connection nor a new visit helps.
    one.voice = Talker::open(&mut one.app, b'1', 4, Protocol::Udp).await;
    one.voice.connected().await;
    one.voice.talk();
    let heard = two.voice.listen().await;
    assert!(heard.voices.is_empty(), "{heard:?}");
    let one = User::enter_from(&service, &cookie, b'1', Protocol::Udp).await;
    one.voice.talk();
    let heard = two.voice.listen().await;
    assert!(heard.voices.is_empty(), "{heard:?}");

    set_mute(&service, &admin, "user_1", false).await;
    sleep(MOMENT).await;
    let heard = two.voice.listen().await;
    let voices: usize = heard.voices.values().sum();
    assert!(voices >= 20, "{heard:?}");
    // What nobody has heard is not missing, or browsers would wait for it.
    assert_eq!(heard.largest_gap, 1);
}

#[tokio::test]
async fn someone_can_be_heard_again_at_the_moment_when_a_mute_ends() {
    let service = Service::start("voice_mute_ends", CONFIG).await;
    let cookie = service.new_user("user_1").await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    let until = Timestamp::now() + SignedDuration::from_secs(3);
    let update = twominal_lounge::models::User::filter_by_username_lower("user_1").update();
    let update = update.muted_until(Some(until));
    update.exec(&mut service.db.clone()).await.unwrap();

    let one = User::enter_from(&service, &cookie, b'1', Protocol::Udp).await;
    one.voice.talk();
    let heard = two.voice.listen().await;
    assert!(Timestamp::now() < until, "this computer is too slow");
    assert!(heard.voices.is_empty(), "{heard:?}");
    let left = until.duration_since(Timestamp::now());
    sleep(Duration::try_from(left).unwrap() + MOMENT).await;
    let heard = two.voice.listen().await;
    assert!(heard.voices.values().sum::<usize>() >= 20, "{heard:?}");
}

/// Two people meet at the entrance and turn their cameras on. A third one comes nearer, and
/// then the first one walks away.
async fn see_each_other(service: &Service, proto: Protocol) {
    let mut one = User::enter(service, b'1', proto).await;
    let mut two = User::enter(service, b'2', proto).await;
    let mut far = User::enter(service, b'3', proto).await;
    one.turn_camera(true).await;
    let (two_cameras, far_cameras) = tokio::join!(two.cameras(), far.cameras());
    assert_eq!(two_cameras, *b"1");
    assert_eq!(far_cameras, *b"");

    let heard = two.voice.listen().await;
    let count = heard.videos[&(0, b'1')];
    assert!((10..=20).contains(&count), "{heard:?}");
    assert_eq!(two.voice.heard().video_starts, [(0, b'1', true)]);
    // Nothing at all is sent to someone who is not connected (SEC-3), or back to the user.
    assert_eq!(far.voice.heard().packets, 0);
    assert_eq!(one.voice.heard().packets, 0);
    assert_eq!(one.voice.heard().keyframes_asked, 0);

    // Someone who comes later needs a keyframe, and does not get anything before it.
    let (x, y) = (one.x, one.y);
    far.walk(x + 5, y).await;
    sleep(SECOND).await;
    let slot = far
        .connected()
        .await
        .iter()
        .find(|c| c.0 == b'1')
        .unwrap()
        .1;
    assert_eq!(far.voice.heard().video_starts, [(slot, b'1', true)]);
    assert!((1..=3).contains(&one.voice.heard().keyframes_asked));

    // Everyone can have the camera on, and talk at the same time.
    two.turn_camera(true).await;
    one.voice.talk();
    let heard = one.voice.listen().await;
    assert_eq!(heard.videos.keys().collect::<Vec<_>>(), [&(0, b'2')]);
    let heard = far.voice.listen().await;
    assert_eq!(
        (heard.voices.len(), heard.videos.len()),
        (1, 2),
        "{heard:?}"
    );
    assert!(heard.voices[&(slot, b'1')] >= 20, "{heard:?}");
    assert!(heard.videos[&(slot, b'1')] >= 10, "{heard:?}");
    two.turn_camera(false).await;

    // The first one walks out of range.
    one.walk(x, y - 6).await;
    sleep(MOMENT).await;
    for user in [&one, &two, &far] {
        let heard = user.voice.listen().await;
        assert_eq!(heard.packets, 0, "{heard:?}");
    }

    // They meet again, in another slot.
    one.walk(x, y - 4).await;
    sleep(SECOND).await;
    assert_eq!(two.cameras().await, *b"1");
    let heard = two.voice.listen().await;
    assert!(heard.videos[&(2, b'1')] >= 10, "{heard:?}");
    assert_eq!(two.voice.heard().video_starts[1..], [(2, b'1', true)]);
    // It is one stream without gaps for the app, whatever was left out in between.
    for user in [&two, &far] {
        for numbers in user.voice.heard().video_numbers.values() {
            let (first, last) = (numbers.first().unwrap(), numbers.last().unwrap());
            assert_eq!(numbers.len() as u64, last - first + 1);
        }
    }

    one.turn_camera(false).await;
    one.voice.mute();
    assert_eq!(two.cameras().await, *b"");
    assert_eq!(two.voice.listen().await.packets, 0);
}

#[tokio::test]
async fn people_see_each_other_while_they_are_near() {
    let service = Service::start("video_udp", CONFIG).await;
    see_each_other(&service, Protocol::Udp).await;
}

#[tokio::test]
async fn people_see_each_other_from_a_network_that_only_lets_tcp_through() {
    let service = Service::start("video_tcp", CONFIG).await;
    see_each_other(&service, Protocol::Tcp).await;
}

/// The first one shares something at the entrance, where only the second one is near. Then the
/// third one comes nearer and shares something too, and at last the first one walks away.
async fn share_with_each_other(service: &Service, proto: Protocol) {
    const SHARP: bool = true;
    const SMALL: bool = false;
    let mut one = User::enter(service, b'1', proto).await;
    let mut two = User::enter(service, b'2', proto).await;
    let mut three = User::enter(service, b'3', proto).await;
    one.turn_share(true).await;
    // This one is too far away, so it makes no difference what the app wants to see.
    three.enlarge(b'1').await;
    let (two_sharers, three_sharers) = tokio::join!(two.sharers(), three.sharers());
    assert_eq!(two_sharers, [(b'1', 0)]);
    assert_eq!(three_sharers, []);

    // It is small until the app says that it is the large one.
    let heard = two.voice.listen().await;
    assert_eq!(heard.shares.keys().collect::<Vec<_>>(), [&(0, b'1', SMALL)]);
    let before = two.voice.heard().share_starts.len();
    two.enlarge(b'1').await;
    sleep(SECOND + MOMENT).await;
    let heard = two.voice.listen().await;
    assert_eq!(heard.shares.keys().collect::<Vec<_>>(), [&(0, b'1', SHARP)]);
    assert!(heard.shares[&(0, b'1', SHARP)] >= 10, "{heard:?}");
    let starts = &two.voice.heard().share_starts[before..];
    assert_eq!(starts, [((0, b'1', SHARP), true)]);
    // Nothing at all is sent to someone who is not connected (SEC-3), or back to the user.
    assert_eq!(three.voice.heard().packets, 0);
    assert_eq!(one.voice.heard().packets, 0);
    // The camera is something else, and works at the same time.
    one.turn_camera(true).await;
    let heard = two.voice.listen().await;
    assert_eq!(heard.videos.keys().collect::<Vec<_>>(), [&(0, b'1')]);
    assert!(heard.shares[&(0, b'1', SHARP)] >= 10, "{heard:?}");
    one.turn_camera(false).await;

    // With two shares, the other one is small, until the user swaps them.
    let (x, y) = (one.x, one.y);
    three.walk(x + 5, y).await;
    three.turn_share(true).await;
    let sharers = two.sharers().await;
    assert_eq!(sharers.len(), 2);
    let slot = sharers.iter().find(|sharer| sharer.0 == b'3').unwrap().1;
    for (large, [first, third]) in [(None, [SHARP, SMALL]), (Some(b'3'), [SMALL, SHARP])] {
        if let Some(name) = large {
            two.enlarge(name).await;
            sleep(SECOND + MOMENT).await;
        }
        let heard = two.voice.listen().await;
        let mut shares: Vec<_> = heard.shares.keys().copied().collect();
        shares.sort_unstable();
        assert_eq!(shares, [(0, b'1', first), (slot, b'3', third)], "{heard:?}");
    }
    // It is different for everyone. This one has not said anything since they are connected.
    let slot = three.sharers().await[0].1;
    let heard = three.voice.listen().await;
    let shares: Vec<_> = heard.shares.keys().collect();
    assert_eq!(shares, [&(slot, b'1', SMALL)], "{heard:?}");
    three.turn_share(false).await;

    // The first one walks out of range, and nothing is sent any more (SHR-3).
    two.enlarge(b'1').await;
    one.walk(x, y - 6).await;
    sleep(MOMENT).await;
    for user in [&one, &two, &three] {
        let heard = user.voice.listen().await;
        assert_eq!(heard.packets, 0, "{heard:?}");
    }
    assert_eq!(two.sharers().await, []);

    // The share goes on, so it is there again when they meet.
    one.walk(x, y - 4).await;
    sleep(SECOND + MOMENT).await;
    let slot = two.sharers().await[0].1;
    let heard = two.voice.listen().await;
    assert!(heard.shares[&(slot, b'1', SHARP)] >= 10, "{heard:?}");
    // Every picture can be shown, and it is one stream without gaps for the app.
    for user in [&two, &three] {
        let heard = user.voice.heard();
        assert!(
            heard
                .share_starts
                .iter()
                .all(|&(_, is_keyframe)| is_keyframe)
        );
        for numbers in heard.share_numbers.values() {
            let (first, last) = (numbers.first().unwrap(), numbers.last().unwrap());
            assert_eq!(numbers.len() as u64, last - first + 1);
        }
    }

    one.turn_share(false).await;
    assert_eq!(two.sharers().await, []);
    assert_eq!(two.voice.listen().await.packets, 0);
}

#[tokio::test]
async fn people_share_with_those_who_are_near() {
    let service = Service::start("share_udp", CONFIG).await;
    share_with_each_other(&service, Protocol::Udp).await;
}

#[tokio::test]
async fn people_share_from_a_network_that_only_lets_tcp_through() {
    let service = Service::start("share_tcp", CONFIG).await;
    share_with_each_other(&service, Protocol::Tcp).await;
}

#[tokio::test]
async fn lost_packets_of_video_are_sent_again() {
    let service = Service::start("video_loss", CONFIG).await;
    let one = User::enter(&service, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    two.voice.controls.send_modify(|c| c.loses_packets = true);
    one.voice.turn_camera(true);
    one.voice.talk();
    sleep(3 * SECOND).await;
    let heard = two.voice.heard();
    // Lost sound is of no use any more when it could come again.
    assert!(heard.largest_gap > 1, "{heard:?}");
    let numbers = &heard.video_numbers[&0];
    // The last ones can still be on their way.
    let expected: Vec<_> = (1..=numbers.last().unwrap() - 15).collect();
    assert!(expected.len() > 50, "{heard:?}");
    let arrived: Vec<_> = numbers.iter().copied().take(expected.len()).collect();
    assert_eq!(arrived, expected);
}

/// Without a picture that moves, there are no packets that could remind the service of those who
/// wait for one.
#[tokio::test]
async fn a_share_in_which_nothing_moves_appears_at_once() {
    let service = Service::start("share_still", CONFIG).await;
    let mut one = User::enter(&service, b'1', Protocol::Udp).await;
    let mut two = User::enter(&service, b'2', Protocol::Udp).await;
    let mut three = User::enter(&service, b'3', Protocol::Udp).await;
    one.voice.controls.send_modify(|c| c.is_share_still = true);
    one.turn_share(true).await;
    sleep(MOMENT).await;

    // Someone who sees it small makes it large.
    two.enlarge(b'1').await;
    sleep(MOMENT).await;
    let heard = two.voice.heard();
    assert!(heard.shares.contains_key(&(0, b'1', true)), "{heard:?}");

    // Someone comes into range, and makes it large before the app can be asked again.
    let (x, y) = (one.x, one.y);
    three.walk(x + 5, y).await;
    let slot = three.sharers().await[0].1;
    sleep(MOMENT).await;
    let heard = three.voice.heard();
    assert!(heard.shares.contains_key(&(slot, b'1', false)), "{heard:?}");
    sleep(SECOND).await;
    two.enlarge(b'3').await;
    two.enlarge(b'1').await;
    sleep(MOMENT).await;
    three.enlarge(b'1').await;
    sleep(SECOND + MOMENT).await;
    let heard = three.voice.heard();
    assert!(heard.shares.contains_key(&(slot, b'1', true)), "{heard:?}");
    // Nobody asks for more once everyone has a picture.
    let asked = one.voice.heard().share_keyframes_asked;
    assert!((2..=3).contains(&asked), "{asked}");
    let heard = one.voice.listen().await;
    assert_eq!(heard.share_keyframes_asked, 0, "{heard:?}");
}

/// Each keyframe costs the one who sends it, and everyone who sees them.
#[tokio::test]
async fn nobody_can_force_others_to_send_many_keyframes() {
    let service = Service::start("video_keyframes", CONFIG).await;
    let one = User::enter(&service, b'1', Protocol::Udp).await;
    let mut two = User::enter(&service, b'2', Protocol::Udp).await;
    two.voice
        .controls
        .send_modify(|c| c.demands_keyframes = true);
    two.enlarge(b'1').await;
    one.voice.turn_camera(true);
    one.voice.turn_share(true);
    sleep(3 * SECOND).await;
    let asked = one.voice.heard();
    assert!((2..=7).contains(&asked.keyframes_asked), "{asked:?}");
    // Those of a sharp share are larger, so there are fewer of them.
    assert!((1..=4).contains(&asked.share_keyframes_asked), "{asked:?}");
    let heard = two.voice.listen().await;
    assert!(heard.videos[&(0, b'1')] >= 10, "{heard:?}");
    assert!(heard.shares[&(0, b'1', true)] >= 10, "{heard:?}");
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
    assert_eq!(one.voice.listen().await.packets, 0);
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
    assert_eq!(two.voice.listen().await.packets, 0);
    assert_eq!(three.voice.listen().await.packets, 0);
    assert_eq!(two.connected().await, []);
    assert_eq!(three.connected().await, []);
}

/// Two people talk, and both have the camera on and share something. Then one of them blocks the
/// other, and undoes it (MOD-1).
async fn block_during_a_conversation(service: &Service, is_in_meeting_room: bool) {
    let blocker = service.new_user("user_1").await;
    let blocked = service.new_user("user_2").await;
    let mut one = User::enter_from(service, &blocker, b'1', Protocol::Udp).await;
    let mut two = User::enter_from(service, &blocked, b'2', Protocol::Udp).await;
    if is_in_meeting_room {
        let walk = async |user: &mut User, x, y| {
            for (x, y) in [(29, 32), (29, 26), (41, 26), (41, 29), (x, y)] {
                user.walk(x, y).await;
            }
        };
        // Too far from each other for the floor, which makes no difference here
        tokio::join!(walk(&mut one, 45, 29), walk(&mut two, 38, 29));
    }
    for user in [&mut one, &mut two] {
        user.voice.talk();
        user.turn_camera(true).await;
        user.turn_share(true).await;
    }
    sleep(SECOND + MOMENT).await;
    let assert_together = async |one: &User, two: &User| {
        let (on_one, on_two) = tokio::join!(one.voice.listen(), two.voice.listen());
        for (heard, other) in [(on_one, b'2'), (on_two, b'1')] {
            assert!(heard.voices.keys().any(|key| key.1 == other), "{heard:?}");
            assert!(heard.videos.keys().any(|key| key.1 == other), "{heard:?}");
            assert!(heard.shares.keys().any(|key| key.1 == other), "{heard:?}");
        }
    };
    assert_together(&one, &two).await;

    for is_blocked in [true, false] {
        let headers = [("content-type", "application/json"), ("cookie", &*blocker)];
        let choice = json!({ "username": "user_2", "is_blocked": is_blocked });
        let response = service.post("/block", &headers, choice.to_string()).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        if is_blocked {
            // What was sent before that can still be on its way.
            sleep(MOMENT / 4).await;
            let (on_one, on_two) = tokio::join!(one.voice.listen(), two.voice.listen());
            assert_eq!((on_one.packets, on_two.packets), (0, 0));
            let (on_one, on_two) = tokio::join!(one.connected(), two.connected());
            assert_eq!((on_one, on_two), (vec![], vec![]));
        }
    }
    sleep(SECOND + MOMENT).await;
    assert_together(&one, &two).await;
}

#[tokio::test]
async fn a_block_ends_a_conversation_on_the_floor() {
    let service = Service::start("voice_block_floor", CONFIG).await;
    block_during_a_conversation(&service, false).await;
}

#[tokio::test]
async fn a_block_ends_a_conversation_in_a_meeting_room() {
    let service = Service::start("voice_block_room", CONFIG).await;
    block_during_a_conversation(&service, true).await;
}

#[tokio::test]
async fn a_new_connection_replaces_the_last_one() {
    let service = Service::start("voice_again", CONFIG).await;
    let mut one = User::enter(&service, b'1', Protocol::Udp).await;
    let two = User::enter(&service, b'2', Protocol::Udp).await;
    two.voice.talk();
    assert!(one.voice.listen().await.packets >= 20);

    // The app has lost its connection, and makes a new one.
    let last = std::mem::replace(
        &mut one.voice,
        Talker::open(&mut one.app, b'1', 4, Protocol::Tcp).await,
    );
    one.voice.connected().await;
    let heard = one.voice.listen().await;
    assert!(heard.voices[&(0, b'2')] >= 20, "{heard:?}");
    assert_eq!(last.listen().await.packets, 0);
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
    quiet.voice.talk_at(-70);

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

/// Everyone in a full lounge talks with the camera on, at the rates of the web app, and is
/// connected to as many others as possible (PRF-2, PRF-7). They all need a connection of their
/// own, so allow enough of them with `ulimit -n 4096`. Then run this with `--release` and
/// `-- --ignored --nocapture`, on Linux, because macOS can be too slow at sending packets.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "this measures and does not check anything"]
async fn how_a_full_lounge_sounds() {
    let service = Service::start("voice_full", "").await;
    let enter = async |name: u8| {
        let response = service
            .sign_up_from(
                &format!("198.51.100.{name}"),
                &format!("user_{name}"),
                service::PASSWORD,
            )
            .await;
        let cookie = service::cookie(&response);
        service
            .change_appearance(&cookie, &service::appearance())
            .await;
        User::enter_from(&service, &cookie, name, Protocol::Udp).await
    };
    let mut users = Vec::new();
    for names in (0..200).collect::<Vec<u8>>().chunks(20) {
        users.extend(futures_util::future::join_all(names.iter().map(|&name| enter(name))).await);
    }
    let mut voices = Vec::new();
    for User { mut app, voice, .. } in users {
        // Nobody may miss a ping while this waits.
        tokio::spawn(async move { while app.next().await.is_some() {} });
        voices.push(voice);
    }
    for voice in &voices {
        // Or everyone would send each picture at the same moment.
        sleep(Duration::from_millis(1)).await;
        voice.controls.send_replace(Controls {
            microphone: Some(-20),
            has_camera: true,
            video_bytes: 800,
            ..Controls::default()
        });
    }
    sleep(3 * SECOND).await;
    let count = |voice: &Talker| {
        let heard = voice.state.borrow();
        let videos: usize = heard.videos.values().sum();
        (heard.delays.len(), videos)
    };
    let before: Vec<_> = voices.iter().map(count).collect();
    let start = Instant::now();
    sleep(10 * SECOND).await;
    let after: Vec<_> = voices.iter().map(count).collect();
    let seconds = start.elapsed().as_secs_f64();

    let mut delays = Vec::new();
    let (mut voice_packets, mut video_packets) = (0, 0);
    for ((voice, before), after) in voices.iter().zip(before).zip(after) {
        delays.extend_from_slice(&voice.state.borrow().delays[before.0..after.0]);
        voice_packets += after.0 - before.0;
        video_packets += after.1 - before.1;
    }
    delays.sort_unstable();
    let partners: usize = voices.iter().map(|v| v.state.borrow().videos.len()).sum();
    println!("connected to {} others", partners as f64 / 200.0);
    // Everyone sends 50 packets with voice and 30 with video in a second.
    for (what, count, rate) in [
        ("voice", voice_packets, 50.0),
        ("video", video_packets, 1000.0 / 33.0),
    ] {
        let share = count as f64 / (seconds * rate * partners as f64);
        println!(
            "{what}: {:.0} packets a second, {:.2}% arrived",
            count as f64 / seconds,
            100.0 * share
        );
    }
    for percent in [50, 95, 99] {
        println!(
            "{percent}% of voice within {:?}",
            delays[delays.len() * percent / 100]
        );
    }
}
