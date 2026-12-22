//! Passes voices and video on from each app to those of the people who the user is
//! connected to. Nothing else ever gets them (SEC-3), and they are never recorded (DAT-2).
//!
//! [`crate::visits`] decides who is connected, and [`crate::voice`] sends and receives. In
//! between, this speaks WebRTC with the apps, but does not touch the network or the clock
//! itself.
//!
//! An app has one connection for as long as its user is in the lounge. It has a line for
//! the microphone and one for the camera, and a slot for everyone who the user can be
//! connected to at the same time, with a line for their voice and one for their video. So
//! nothing has to be negotiated again while people walk around.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use str0m::change::SdpOffer;
use str0m::media::{Direction, KeyframeRequestKind, MediaKind, Mid, Pt};
use str0m::net::{Protocol, Receive, TcpType, Transmit};
use str0m::rtp::{ExtensionValues, RtpPacket, RtpWrite, Ssrc, Vp8Descriptor};
use str0m::{Candidate, IceConnectionState, Input, Output, Rtc, RtcConfig, RtcError, crypto};
use tokio::sync::mpsc::UnboundedSender;

/// Opus always counts time in steps of 1/48,000 seconds.
const VOICE_TICKS_PER_MS: u32 = 48;

/// Video always counts time in steps of 1/90,000 seconds.
const VIDEO_TICKS_PER_MS: u32 = 90;

/// Sound above this level is speech. It is measured in decibels below the loudest
/// possible sound, after the browser has removed steady noise.
const SPEECH_LEVEL: i8 = -50;

/// How many packets of speech there have to be in a second, so that a click or a cough
/// does not count. Browsers send one every 20 ms.
const SPEECH_PACKETS: u32 = 10;

/// Four times as many as browsers send. Without this, a changed app could flood
/// everyone nearby.
const MAX_VOICE_PACKETS_PER_SECOND: u32 = 200;

/// The same for video, at the rate that `web/src/voice.svelte.ts` allows.
const MAX_VIDEO_PACKETS_PER_SECOND: u32 = 120;

/// How far a voice can fall behind the clock. The network holds packets back for less time
/// than this, and nobody is faster at muting and unmuting the microphone.
const MAX_VOICE_LAG: Duration = Duration::from_millis(200);

/// How long an app has at least until it is asked for another keyframe. Each one takes as
/// much as many other pictures, and everyone who sees the user gets it.
const KEYFRAME_GAP: Duration = Duration::from_millis(500);

/// Far more than there are at any time. Only an app that keeps changing its address
/// gets there.
const MAX_SOURCES: usize = 10_000;

/// What the relay is told to do.
#[derive(Debug)]
pub enum Command {
    /// The app of a user wants a connection for voice and video. It replaces the last one.
    Open {
        user_id: u64,
        /// What the app can do, and how to reach it, as WebRTC describes it.
        offer: String,
        events: UnboundedSender<Event>,
    },
    /// Who is in each slot of a user from now on, with their voice and their video. These
    /// are only passed on if both sides hear each other.
    Hear {
        user_id: u64,
        voices: Vec<Option<u64>>,
    },
    /// The visit of a user has ended.
    Leave { user_id: u64 },
}

/// What the relay tells about the connection of a user.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// The answer to the offer of the app.
    Answer(String),
    /// The user is talking. Comes at most once a second.
    Speech,
}

pub struct Relay {
    /// The public address, for both UDP and TCP.
    address: SocketAddr,
    config: RtcConfig,
    /// The connections to the apps, by user ID.
    peers: HashMap<u64, Peer>,
    /// Whose voice is in each slot, by the ID of the user who hears them.
    voices: HashMap<u64, Vec<Option<u64>>>,
    /// Whose packets come from which address, so that not every packet needs a search.
    sources: HashMap<(Protocol, SocketAddr), u64>,
    /// Sound and video that have arrived and are not passed on yet, with who they are from.
    arrived: VecDeque<(u64, MediaKind, RtpPacket)>,
    outgoing: Vec<Transmit>,
}

impl Relay {
    pub fn new(address: SocketAddr) -> Self {
        let provider = crypto::from_feature_flags();
        // One for everyone, because it takes a while to make. It is as good as new after
        // each start, and the apps learn over the live connection which one to expect.
        let certificate = provider.dtls_provider.generate_certificate();
        let config = Rtc::builder()
            .set_dtls_cert(certificate.expect("the system can make a certificate"))
            // Apps connect to the service, and never the other way round. This is why it
            // does not matter what kind of router they are behind (VOC-12).
            .set_ice_lite(true)
            // Passes on each packet at once, and does not wait for those that are missing.
            .set_rtp_mode(true)
            .clear_codecs()
            .enable_opus(true, false)
            // Every browser can send and show this one, so all of them see each other.
            .enable_vp8(true);
        Self {
            address,
            config,
            peers: HashMap::new(),
            voices: HashMap::new(),
            sources: HashMap::new(),
            arrived: VecDeque::new(),
            outgoing: Vec::new(),
        }
    }

    pub fn handle(&mut self, command: Command, now: Instant) {
        match command {
            Command::Open {
                user_id,
                offer,
                events,
            } => {
                self.peers.remove(&user_id);
                let open = || Peer::open(&self.config, self.address, &offer, events, now);
                // What an app sends can be anything. Without an answer, it tries again.
                if let Some(peer) = guard(open) {
                    self.peers.insert(user_id, peer);
                    self.drain(user_id);
                }
            }
            Command::Hear { user_id, voices } => {
                if let Some(peer) = self.peers.get_mut(&user_id) {
                    let last = self.voices.get(&user_id);
                    let last = last.into_iter().flatten();
                    let last = last.copied().chain(std::iter::repeat(None));
                    for (slot, (voice, last)) in voices.iter().zip(last).enumerate() {
                        if *voice != last {
                            peer.empty(slot);
                        }
                    }
                }
                self.voices.insert(user_id, voices);
            }
            Command::Leave { user_id } => {
                self.peers.remove(&user_id);
                self.voices.remove(&user_id);
            }
        }
        self.pass_on(now);
    }

    /// Takes in what has arrived from the network, and returns whether it belongs to
    /// anyone.
    pub fn receive(
        &mut self,
        proto: Protocol,
        source: SocketAddr,
        packet: &[u8],
        now: Instant,
    ) -> bool {
        let Some(contents) = guard(|| Ok(packet.try_into()?)) else {
            return false;
        };
        let receive = Receive {
            proto,
            source,
            // Not the address inside a container or behind a router, because the apps do
            // not know about that one.
            destination: self.address,
            contents,
        };
        let input = Input::Receive(now, receive);
        let accepts = |peer: &Peer| guard(|| Ok(peer.rtc.accepts(&input))) == Some(true);
        let known = self.sources.get(&(proto, source)).copied();
        let known = known.filter(|user_id| self.peers.get(user_id).is_some_and(accepts));
        let user_id = known.or_else(|| {
            let mut peers = self.peers.iter();
            let (&user_id, _) = peers.find(|(_, peer)| accepts(peer))?;
            if self.sources.len() >= MAX_SOURCES {
                self.sources.clear();
            }
            self.sources.insert((proto, source), user_id);
            Some(user_id)
        });
        let Some(user_id) = user_id else {
            return false;
        };
        self.change(user_id, |peer| peer.rtc.handle_input(input));
        self.pass_on(now);
        true
    }

    /// When to call [`Self::tick`] next.
    pub fn next_tick(&self) -> Option<Instant> {
        self.peers.values().map(|peer| peer.next_tick).min()
    }

    /// Does everything that is due now, such as reports about lost packets.
    pub fn tick(&mut self, now: Instant) {
        let is_due = |(&user_id, peer): (&u64, &Peer)| (peer.next_tick <= now).then_some(user_id);
        let due: Vec<_> = self.peers.iter().filter_map(is_due).collect();
        for user_id in due {
            self.change(user_id, |peer| peer.rtc.handle_input(Input::Timeout(now)));
        }
        self.pass_on(now);
    }

    /// Everything that has to be sent now.
    pub fn take_outgoing(&mut self) -> Vec<Transmit> {
        std::mem::take(&mut self.outgoing)
    }

    /// Does something with the connection of a user, and everything that follows from it.
    fn change(&mut self, user_id: u64, action: impl FnOnce(&mut Peer) -> Result<(), RtcError>) {
        let Some(peer) = self.peers.get_mut(&user_id) else {
            return;
        };
        if guard(|| action(peer)).is_none() {
            self.peers.remove(&user_id);
            return;
        }
        self.drain(user_id);
    }

    /// Takes everything out of a connection that came from the last change. This has to
    /// happen before the next one.
    fn drain(&mut self, user_id: u64) {
        while let Some(peer) = self.peers.get_mut(&user_id) {
            use str0m::Event::{
                Closed, IceConnectionStateChange, KeyframeRequest, MediaAdded, RtpPacket,
            };
            match guard(|| peer.rtc.poll_output()) {
                Some(Output::Timeout(next)) if peer.rtc.is_alive() => {
                    peer.next_tick = next;
                    return;
                }
                Some(Output::Transmit(packet)) => self.outgoing.push(packet),
                Some(Output::Event(MediaAdded(line))) => peer.add_line(line.mid, line.direction),
                Some(Output::Event(RtpPacket(packet))) => {
                    if let Some(kind) = peer.takes(&packet) {
                        self.arrived.push_back((user_id, kind, packet));
                    }
                }
                Some(Output::Event(KeyframeRequest(request))) => peer.lose_picture(request.mid),
                // The app is gone, or has lost its way to the service. It opens a new
                // connection if its user is still here.
                None
                | Some(Output::Timeout(_))
                | Some(Output::Event(
                    Closed | IceConnectionStateChange(IceConnectionState::Disconnected),
                )) => {
                    self.peers.remove(&user_id);
                }
                Some(Output::Event(_)) => {}
            }
        }
    }

    /// Passes on the sound and the video that have arrived.
    fn pass_on(&mut self, now: Instant) {
        while let Some((sender, kind, packet)) = self.arrived.pop_front() {
            let packet = Arrived {
                sender,
                kind,
                starts_keyframe: kind.is_video() && starts_keyframe(&packet.payload),
                packet,
            };
            let mut needs_keyframe = false;
            let receivers = self.voices.get(&sender).cloned().unwrap_or_default();
            for receiver in receivers.into_iter().flatten() {
                // Only if this person hears the sender too (VOC-2)
                let voices = self.voices.get(&receiver).into_iter().flatten();
                let mut voices = voices.zip(0..);
                let Some((_, slot)) = voices.find(|&(&voice, _)| voice == Some(sender)) else {
                    continue;
                };
                self.change(receiver, |peer| {
                    needs_keyframe |= peer.play(slot, &packet, now);
                    Ok(())
                });
            }
            if needs_keyframe {
                self.change(sender, |peer| {
                    peer.ask_for_keyframe(packet.packet.header.ssrc, now);
                    Ok(())
                });
            }
        }
    }
}

/// A packet that somebody has sent.
struct Arrived {
    sender: u64,
    kind: MediaKind,
    /// Whether this is the first packet of a picture that needs no other one before it.
    starts_keyframe: bool,
    packet: RtpPacket,
}

fn starts_keyframe(payload: &[u8]) -> bool {
    Vp8Descriptor::parse(payload).is_ok_and(|descriptor| descriptor.starts_keyframe(payload))
}

/// Does something with what others have sent. If it fails, that must only be a problem for
/// one connection. A fault in the library would otherwise let anyone stop the service.
fn guard<T>(action: impl FnOnce() -> Result<T, RtcError>) -> Option<T> {
    // Whatever was changed only halfway is thrown away by those who call this.
    catch_unwind(AssertUnwindSafe(action)).ok()?.ok()
}

/// The connection to the app of a user.
struct Peer {
    rtc: Rtc,
    next_tick: Instant,
    events: UnboundedSender<Event>,
    /// How the app calls the format of its sound, once the line for it is there.
    microphone: Option<Pt>,
    /// The same for its video. Apps from before there was any do not have this line.
    camera: Option<Pt>,
    /// Where the voice of the person in each slot goes.
    voices: Vec<Line>,
    /// Where their video goes.
    videos: Vec<Line>,
    /// What has arrived since the last full second.
    recent: Recent,
    /// When the app was last asked for a keyframe.
    keyframe_asked_at: Option<Instant>,
}

/// The place for the voice or the video of one person who the user is connected to.
struct Line {
    mid: Mid,
    /// How the app calls the format of this.
    format: Pt,
    stream: Stream,
    /// Whether the app cannot show any more video without a keyframe.
    has_lost_picture: bool,
}

impl Line {
    fn new(mid: Mid, format: Pt, ticks_per_ms: u32) -> Self {
        Self {
            mid,
            format,
            stream: Stream::new(ticks_per_ms),
            has_lost_picture: false,
        }
    }
}

struct Recent {
    since: Instant,
    voice_packets: u32,
    speech: u32,
    video_packets: u32,
}

impl Recent {
    fn new(since: Instant) -> Self {
        Self {
            since,
            voice_packets: 0,
            speech: 0,
            video_packets: 0,
        }
    }
}

impl Peer {
    /// Answers the offer of an app.
    fn open(
        config: &RtcConfig,
        address: SocketAddr,
        offer: &str,
        events: UnboundedSender<Event>,
        now: Instant,
    ) -> Result<Self, RtcError> {
        let offer = SdpOffer::from_sdp_string(offer)?;
        let mut rtc = config.clone().build(now);
        let udp = Candidate::builder().udp().host(address).build()?;
        // For networks that let no UDP through. Browsers only use it then.
        let tcp = Candidate::builder().tcp().host(address);
        let tcp = tcp.tcptype(TcpType::Passive).build()?;
        rtc.add_local_candidate(udp);
        rtc.add_local_candidate(tcp);
        let answer = rtc.sdp_api().accept_offer(offer)?;
        // An error only means that the user has just left.
        let _ = events.send(Event::Answer(answer.to_sdp_string()));
        Ok(Self {
            rtc,
            next_tick: now,
            events,
            microphone: None,
            camera: None,
            voices: Vec::new(),
            videos: Vec::new(),
            recent: Recent::new(now),
            keyframe_asked_at: None,
        })
    }

    /// Takes note of a line in the offer. Those of the same kind come in the same order as
    /// there, which is how both sides know the number of a slot.
    fn add_line(&mut self, mid: Mid, direction: Direction) {
        let Some(media) = self.rtc.media(mid) else {
            return;
        };
        let Some(&format) = media.remote_pts().first() else {
            return;
        };
        match (direction, media.kind()) {
            (Direction::RecvOnly, MediaKind::Audio) => self.microphone = Some(format),
            (Direction::RecvOnly, MediaKind::Video) => self.camera = Some(format),
            (Direction::SendOnly, MediaKind::Audio) => {
                self.voices.push(Line::new(mid, format, VOICE_TICKS_PER_MS));
            }
            (Direction::SendOnly, MediaKind::Video) => {
                self.videos.push(Line::new(mid, format, VIDEO_TICKS_PER_MS));
            }
            (Direction::SendRecv | Direction::Inactive, _) => {}
        }
    }

    /// Gets a slot ready for someone else.
    fn empty(&mut self, slot: usize) {
        let lines = [&mut self.voices, &mut self.videos];
        for line in lines.into_iter().filter_map(|lines| lines.get_mut(slot)) {
            line.stream.source = None;
        }
    }

    /// What a packet of the user is, if it is one to pass on. They may be talking.
    fn takes(&mut self, packet: &RtpPacket) -> Option<MediaKind> {
        let now = packet.timestamp;
        if now.duration_since(self.recent.since) >= Duration::from_secs(1) {
            self.recent = Recent::new(now);
        }
        let recent = &mut self.recent;
        let format = Some(packet.header.payload_type);
        if format == self.microphone {
            recent.voice_packets += 1;
            let level = packet.header.ext_vals.audio_level;
            if level.is_some_and(|level| level > SPEECH_LEVEL) {
                recent.speech += 1;
                if recent.speech == SPEECH_PACKETS {
                    let _ = self.events.send(Event::Speech);
                }
            }
            (recent.voice_packets <= MAX_VOICE_PACKETS_PER_SECOND).then_some(MediaKind::Audio)
        } else if format == self.camera {
            recent.video_packets += 1;
            (recent.video_packets <= MAX_VIDEO_PACKETS_PER_SECOND).then_some(MediaKind::Video)
        } else {
            None
        }
    }

    /// Lets the user hear or see a packet of someone, and returns whether that needs a
    /// keyframe.
    fn play(&mut self, slot: usize, arrived: &Arrived, now: Instant) -> bool {
        if !self.rtc.is_connected() {
            return false;
        }
        let is_video = arrived.kind.is_video();
        let lines = match arrived.kind {
            MediaKind::Audio => &mut self.voices,
            MediaKind::Video => &mut self.videos,
        };
        let Some(line) = lines.get_mut(slot) else {
            return false;
        };
        let packet = &arrived.packet;
        let source = (arrived.sender, *packet.header.ssrc);
        if arrived.starts_keyframe {
            line.has_lost_picture = false;
        } else if is_video && line.stream.source != Some(source) {
            // Everything until then only makes sense to those who have seen what was before.
            return true;
        }
        let needs_keyframe = line.has_lost_picture;
        let (number, time) = (*packet.seq_no, packet.header.timestamp);
        if !is_video && line.stream.has_stood_still(number, time, now) {
            line.stream.source = None;
        }
        let Some(next) = line.stream.next(source, number, time, now) else {
            return needs_keyframe;
        };
        let mut api = self.rtc.direct_api();
        if let Some(stream) = api.stream_tx_by_mid(line.mid, None) {
            let level = ExtensionValues {
                audio_level: packet.header.ext_vals.audio_level,
                voice_activity: packet.header.ext_vals.voice_activity,
                ..Default::default()
            };
            let payload = packet.payload.clone();
            // It means that sound begins here, but that a picture ends here.
            let marker = packet.header.marker || (next.is_first && !is_video);
            let write = RtpWrite::new(line.format, next.number.into(), next.time, now, payload)
                .marker(marker)
                // A lost packet of video would spoil all pictures until the next keyframe.
                .nackable(is_video)
                .ext_vals(level);
            stream.write_rtp(write);
        }
        needs_keyframe
    }

    /// Takes note that the app cannot show the video on a line any more.
    fn lose_picture(&mut self, mid: Mid) {
        if let Some(line) = self.videos.iter_mut().find(|line| line.mid == mid) {
            line.has_lost_picture = true;
        }
    }

    /// Asks the app for a keyframe, unless that has just happened. Whoever still needs one
    /// then says so again with the next packet.
    fn ask_for_keyframe(&mut self, ssrc: Ssrc, now: Instant) {
        let last = self.keyframe_asked_at;
        if last.is_some_and(|at| now.duration_since(at) < KEYFRAME_GAP) {
            return;
        }
        if let Some(stream) = self.rtc.direct_api().stream_rx(&ssrc) {
            stream.request_keyframe(KeyframeRequestKind::Pli);
            self.keyframe_asked_at = Some(now);
        }
    }
}

/// Makes one stream out of the voices that are in a slot one after the other, or out of the
/// videos. Apps would otherwise take the packets of a new voice for very late or very early
/// ones of the last.
#[derive(Debug)]
struct Stream {
    ticks_per_ms: u32,
    /// Who is in the slot, and which of their streams this is. Not set until the first
    /// packet of a new voice.
    source: Option<(u64, u32)>,
    /// The first packet of this voice, as it has arrived and as it was sent.
    first_in: Packet,
    first_out: Packet,
    /// The latest packet that was sent, and when that was.
    last: Packet,
    last_at: Option<Instant>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Packet {
    number: u64,
    time: u32,
    is_first: bool,
}

impl Stream {
    fn new(ticks_per_ms: u32) -> Self {
        Self {
            ticks_per_ms,
            source: None,
            first_in: Packet::default(),
            first_out: Packet::default(),
            last: Packet::default(),
            last_at: None,
        }
    }

    /// The number and the time that a packet gets in this stream. Packets from before the
    /// voice was in the slot do not get any.
    fn next(&mut self, source: (u64, u32), number: u64, time: u32, now: Instant) -> Option<Packet> {
        let is_first = self.source != Some(source);
        if is_first {
            let pause = self.last_at.map_or(0, |at| {
                let ms = now.duration_since(at).as_millis() as u32;
                ms.wrapping_mul(self.ticks_per_ms)
            });
            self.source = Some(source);
            self.first_in = Packet {
                number,
                time,
                is_first,
            };
            self.first_out = Packet {
                number: self.last.number + 1,
                time: self.last.time.wrapping_add(pause),
                is_first,
            };
        }
        let packet = Packet {
            is_first,
            ..self.place(number, time)?
        };
        if packet.number > self.last.number {
            self.last = packet;
            self.last_at = Some(now);
        }
        Some(packet)
    }

    /// Whether the time in the packets has stood still since the last one. Some browsers do
    /// not count the time while the microphone is muted. Without a new beginning after that,
    /// apps would take every packet for a late one, and play the voice with a long delay.
    fn has_stood_still(&self, number: u64, time: u32, now: Instant) -> bool {
        let (Some(last_at), Some(packet)) = (self.last_at, self.place(number, time)) else {
            return false;
        };
        let passed = packet.time.wrapping_sub(self.last.time) / self.ticks_per_ms;
        let passed = Duration::from_millis(passed.into());
        let lag = now.duration_since(last_at).saturating_sub(passed);
        packet.number > self.last.number && lag > MAX_VOICE_LAG
    }

    /// Where a packet of the voice in the slot belongs, unless it is from before that.
    fn place(&self, number: u64, time: u32) -> Option<Packet> {
        let since = number.checked_sub(self.first_in.number)?;
        let passed = time.wrapping_sub(self.first_in.time);
        Some(Packet {
            number: self.first_out.number + since,
            time: self.first_out.time.wrapping_add(passed),
            is_first: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// The number and the time of a packet in the stream.
    fn next(
        stream: &mut Stream,
        source: (u64, u32),
        packet: (u64, u32),
        now: Instant,
    ) -> Option<(u64, u32, bool)> {
        let packet = stream.next(source, packet.0, packet.1, now)?;
        Some((packet.number, packet.time, packet.is_first))
    }

    #[test]
    fn a_slot_sounds_like_one_stream_when_its_voice_changes() {
        let mut stream = Stream::new(VOICE_TICKS_PER_MS);
        let start = Instant::now();
        let (one, other) = ((1, 10), (2, 20));
        let first = next(&mut stream, one, (70_000, 5000), start);
        assert_eq!(first, Some((1, 0, true)));
        // One is lost, and one comes too late.
        let now = start + 40 * MS;
        let packet = next(&mut stream, one, (70_002, 6920), now);
        assert_eq!(packet, Some((3, 1920, false)));
        let packet = next(&mut stream, one, (70_001, 5960), now);
        assert_eq!(packet, Some((2, 960, false)));

        // The pause between the two voices counts too.
        let now = now + 100 * MS;
        let packet = next(&mut stream, other, (3, u32::MAX), now);
        assert_eq!(packet, Some((4, 1920 + 4800, true)));
        let packet = next(&mut stream, other, (4, 959), now + 20 * MS);
        assert_eq!(packet, Some((5, 1920 + 4800 + 960, false)));
        // This was said before the other voice came.
        assert_eq!(next(&mut stream, other, (2, 0), now), None);

        // The same person comes back after a while.
        stream.source = None;
        let now = now + 1020 * MS;
        let packet = next(&mut stream, other, (900, 1000), now);
        assert_eq!(packet, Some((6, 1920 + 4800 + 960 + 48_000, true)));
    }

    #[test]
    fn a_voice_whose_clock_stands_still_has_a_new_beginning() {
        let mut stream = Stream::new(VOICE_TICKS_PER_MS);
        let start = Instant::now();
        let voice = (1, 10);
        next(&mut stream, voice, (1, 5000), start);
        // The next packet, after the app has counted this much of the time that has passed
        for (passed, counted, expected) in [
            (20, 20, false),
            // The network has held it back for a while.
            (200, 20, false),
            // The microphone was muted, and the app has counted that or not.
            (5000, 5000, false),
            (5000, 20, true),
            // This makes no sense.
            (5000, -20, false),
        ] {
            let time = 5000_u32.wrapping_add_signed(counted * 48);
            let now = start + passed * MS;
            let result = stream.has_stood_still(2, time, now);
            assert_eq!(result, expected, "{passed} {counted}");
        }
        // This one is not new.
        assert!(!stream.has_stood_still(1, 5000, start + 5000 * MS));

        stream.source = None;
        let packet = next(&mut stream, voice, (2, 5960), start + 5000 * MS);
        assert_eq!(packet, Some((2, 240_000, true)));
    }

    #[test]
    fn video_has_a_clock_of_its_own() {
        let mut stream = Stream::new(VIDEO_TICKS_PER_MS);
        let start = Instant::now();
        let first = next(&mut stream, (1, 10), (1, 5000), start);
        assert_eq!(first, Some((1, 0, true)));
        let packet = next(&mut stream, (2, 20), (7, 0), start + 100 * MS);
        assert_eq!(packet, Some((2, 9000, true)));
    }

    #[test]
    fn only_the_first_packet_of_a_keyframe_starts_one() {
        for (payload, expected) in [
            (&[0x10, 0][..], true),
            // With a number for the picture, as browsers send it
            (&[0x90, 0x80, 0x81, 0x23, 0], true),
            // A picture that needs the last one, and later parts of pictures
            (&[0x10, 1], false),
            (&[0, 0], false),
            (&[0x11, 0], false),
            // Not VP8
            (&[], false),
            (&[0x10], false),
            (&[0x90, 0x80, 0x81], false),
        ] {
            assert_eq!(starts_keyframe(payload), expected, "{payload:?}");
        }
    }

    #[test]
    fn what_makes_no_sense_is_ignored() {
        let address = "127.0.0.1:8081".parse().unwrap();
        let mut relay = Relay::new(address);
        let now = Instant::now();
        let (events, mut answers) = mpsc::unbounded_channel();
        for offer in [
            "",
            "hello",
            "v=0\r\n",
            "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\n",
        ] {
            let (offer, events) = (offer.to_owned(), events.clone());
            let user_id = 1;
            let open = Command::Open {
                user_id,
                offer,
                events,
            };
            relay.handle(open, now);
            assert!(relay.peers.is_empty());
            assert!(answers.try_recv().is_err());
        }
        for packet in [&b""[..], b"hello", &[0; 100], &[0x80; 1000]] {
            assert!(!relay.receive(Protocol::Udp, address, packet, now));
        }
        assert!(relay.take_outgoing().is_empty());
        assert_eq!(relay.next_tick(), None);
    }
}
