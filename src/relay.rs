//! Passes voices on from each app to those of the people who the user is connected to.
//! Nothing else ever gets a voice (SEC-3), and voices are never recorded (DAT-2).
//!
//! [`crate::visits`] decides who is connected, and [`crate::voice`] sends and receives. In
//! between, this speaks WebRTC with the apps, but does not touch the network or the clock
//! itself.
//!
//! An app has one connection for as long as its user is in the lounge. It has a line for
//! the microphone, and a slot for each voice that the user can hear at the same time. So
//! nothing has to be negotiated again while people walk around.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use str0m::change::SdpOffer;
use str0m::media::{Direction, Mid, Pt};
use str0m::net::{Protocol, Receive, TcpType, Transmit};
use str0m::rtp::{ExtensionValues, RtpPacket, RtpWrite};
use str0m::{Candidate, IceConnectionState, Input, Output, Rtc, RtcConfig, RtcError, crypto};
use tokio::sync::mpsc::UnboundedSender;

/// Opus always counts time in steps of 1/48,000 seconds.
const TICKS_PER_MS: u32 = 48;

/// Sound above this level is speech. It is measured in decibels below the loudest
/// possible sound, after the browser has removed steady noise.
const SPEECH_LEVEL: i8 = -50;

/// How many packets of speech there have to be in a second, so that a click or a cough
/// does not count. Browsers send one every 20 ms.
const SPEECH_PACKETS: u32 = 10;

/// Four times as many as browsers send. Without this, a changed app could flood
/// everyone nearby.
const MAX_PACKETS_PER_SECOND: u32 = 200;

/// Far more than there are at any time. Only an app that keeps changing its address
/// gets there.
const MAX_SOURCES: usize = 10_000;

/// What the relay is told to do.
#[derive(Debug)]
pub enum Command {
    /// The app of a user wants a connection for voice. It replaces the last one.
    Open {
        user_id: u64,
        /// What the app can do, and how to reach it, as WebRTC describes it.
        offer: String,
        events: UnboundedSender<Event>,
    },
    /// Whose voice is in each slot of a user from now on. A voice is only passed on if
    /// both sides hear each other.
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
    /// Sound that has arrived and is not passed on yet, with who has said it.
    heard: VecDeque<(u64, RtpPacket)>,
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
            .enable_opus(true, false);
        Self {
            address,
            config,
            peers: HashMap::new(),
            voices: HashMap::new(),
            sources: HashMap::new(),
            heard: VecDeque::new(),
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
                    for ((slot, voice), last) in peer.slots.iter_mut().zip(&voices).zip(last) {
                        if *voice != last {
                            slot.stream.source = None;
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
            use str0m::Event::{Closed, IceConnectionStateChange, MediaAdded, RtpPacket};
            match guard(|| peer.rtc.poll_output()) {
                Some(Output::Timeout(next)) if peer.rtc.is_alive() => {
                    peer.next_tick = next;
                    return;
                }
                Some(Output::Transmit(packet)) => self.outgoing.push(packet),
                Some(Output::Event(MediaAdded(line))) => peer.add_line(line.mid, line.direction),
                Some(Output::Event(RtpPacket(packet))) => {
                    if peer.takes(&packet) {
                        self.heard.push_back((user_id, packet));
                    }
                }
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

    /// Passes on the sound that has arrived.
    fn pass_on(&mut self, now: Instant) {
        while let Some((speaker, packet)) = self.heard.pop_front() {
            let listeners = self.voices.get(&speaker).cloned().unwrap_or_default();
            for listener in listeners.into_iter().flatten() {
                // Only if this person hears the speaker too (VOC-2)
                let voices = self.voices.get(&listener).into_iter().flatten();
                let mut voices = voices.zip(0..);
                let Some((_, slot)) = voices.find(|&(&voice, _)| voice == Some(speaker)) else {
                    continue;
                };
                self.change(listener, |peer| {
                    peer.play(slot, speaker, &packet, now);
                    Ok(())
                });
            }
        }
    }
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
    slots: Vec<Slot>,
    /// What has arrived since the last full second.
    recent: Recent,
}

/// The place for one voice that the user hears.
struct Slot {
    mid: Mid,
    /// How the app calls the format of the sound.
    format: Pt,
    stream: Stream,
}

struct Recent {
    since: Instant,
    packets: u32,
    speech: u32,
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
            slots: Vec::new(),
            recent: Recent {
                since: now,
                packets: 0,
                speech: 0,
            },
        })
    }

    /// Takes note of a line in the offer. They come in the same order as there, which is
    /// how both sides know the number of a slot.
    fn add_line(&mut self, mid: Mid, direction: Direction) {
        let media = self.rtc.media(mid);
        let Some(&format) = media.and_then(|media| media.remote_pts().first()) else {
            return;
        };
        match direction {
            Direction::RecvOnly => self.microphone = Some(format),
            Direction::SendOnly => self.slots.push(Slot {
                mid,
                format,
                stream: Stream::default(),
            }),
            Direction::SendRecv | Direction::Inactive => {}
        }
    }

    /// Whether to pass on a packet of the user, who may be talking.
    fn takes(&mut self, packet: &RtpPacket) -> bool {
        let Recent {
            since,
            packets,
            speech,
        } = &mut self.recent;
        if packet.timestamp.duration_since(*since) >= Duration::from_secs(1) {
            (*since, *packets, *speech) = (packet.timestamp, 0, 0);
        }
        *packets += 1;
        let level = packet.header.ext_vals.audio_level;
        if level.is_some_and(|level| level > SPEECH_LEVEL) {
            *speech += 1;
            if *speech == SPEECH_PACKETS {
                let _ = self.events.send(Event::Speech);
            }
        }
        *packets <= MAX_PACKETS_PER_SECOND && self.microphone == Some(packet.header.payload_type)
    }

    /// Lets the user hear a packet of someone.
    fn play(&mut self, slot: usize, speaker: u64, packet: &RtpPacket, now: Instant) {
        if !self.rtc.is_connected() {
            return;
        }
        let Some(slot) = self.slots.get_mut(slot) else {
            return;
        };
        let source = (speaker, *packet.header.ssrc);
        let (number, time) = (*packet.seq_no, packet.header.timestamp);
        let Some(next) = slot.stream.next(source, number, time, now) else {
            return;
        };
        let mut api = self.rtc.direct_api();
        if let Some(stream) = api.stream_tx_by_mid(slot.mid, None) {
            let level = ExtensionValues {
                audio_level: packet.header.ext_vals.audio_level,
                voice_activity: packet.header.ext_vals.voice_activity,
                ..Default::default()
            };
            let payload = packet.payload.clone();
            let write = RtpWrite::new(slot.format, next.number.into(), next.time, now, payload)
                .marker(next.is_first || packet.header.marker)
                .ext_vals(level);
            stream.write_rtp(write);
        }
    }
}

/// Makes one stream out of the voices that are in a slot one after the other. Apps would
/// otherwise take the packets of a new voice for very late or very early ones of the last.
#[derive(Debug, Default)]
struct Stream {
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
    /// The number and the time that a packet gets in this stream. Packets from before the
    /// voice was in the slot do not get any.
    fn next(&mut self, source: (u64, u32), number: u64, time: u32, now: Instant) -> Option<Packet> {
        let is_first = self.source != Some(source);
        if is_first {
            let pause = self.last_at.map_or(0, |at| {
                let ms = now.duration_since(at).as_millis() as u32;
                ms.wrapping_mul(TICKS_PER_MS)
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
        let since = number.checked_sub(self.first_in.number)?;
        let passed = time.wrapping_sub(self.first_in.time);
        let packet = Packet {
            number: self.first_out.number + since,
            time: self.first_out.time.wrapping_add(passed),
            is_first,
        };
        if packet.number > self.last.number {
            self.last = packet;
            self.last_at = Some(now);
        }
        Some(packet)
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
        let mut stream = Stream::default();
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
