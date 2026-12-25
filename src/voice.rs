//! The network port for voice, video and shares. Apps send them straight to it, and not
//! through the https address, because that would add delay. They are encrypted all the same
//! (SEC-1).
//!
//! [`crate::relay`] decides what to do with the packets. This only sends and receives
//! them, with UDP and, for networks that do not let that through, with TCP.

use std::collections::HashMap;
use std::error::Error;
use std::fmt::{self, Display};
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::net::{DatagramSend, Protocol, Transmit};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout};

use crate::config::Config;
use crate::relay::{Command, Relay};

/// More than fits through the internet in one piece.
const MAX_PACKET_BYTES: usize = 2000;

/// How long a TCP connection can be quiet. Browsers check every few seconds whether it
/// still works, so nobody is there any more after this.
const TCP_TIMEOUT: Duration = Duration::from_secs(30);

/// Packets that can wait until a TCP connection takes them, which is about half a second of
/// nine people with their cameras on who all share something, and a large keyframe. Later ones
/// are lost, because old sound is of no use to anyone.
const TCP_BACKLOG: usize = 800;

/// How often the relay can be ahead of the network. This is less than a tenth of a second
/// when 200 people talk at the same time with their cameras on, and later packets are lost.
const UDP_BACKLOG: usize = 1000;

/// Packets from all TCP connections that can wait for the relay.
const RELAY_BACKLOG: usize = 256;

/// TCP connections from those who are not in the lounge, or not any more. There is also
/// room for two from everyone who is, because a new one can overlap with the last one.
const SPARE_TCP_CONNECTIONS: usize = 100;

/// The port for voice, video and shares, and everything that goes through it.
pub struct Voice {
    /// Where the apps send all of them.
    address: SocketAddr,
    /// Whether the config file has an address for voice.
    is_address_set: bool,
    udp: Arc<UdpSocket>,
    tcp: TcpListener,
    /// Those who are connected with TCP.
    connections: HashMap<SocketAddr, mpsc::Sender<DatagramSend>>,
    max_connections: usize,
    commands: (
        mpsc::UnboundedSender<Command>,
        mpsc::UnboundedReceiver<Command>,
    ),
    from_tcp: (mpsc::Sender<FromTcp>, mpsc::Receiver<FromTcp>),
}

/// What a TCP connection has received. It has ended if there is no packet.
struct FromTcp {
    source: SocketAddr,
    packet: Option<Vec<u8>>,
}

impl Voice {
    /// Reserves the port, so that nothing else can use it.
    pub async fn reserve(config: &Config) -> Result<Self, PortError> {
        let ip = config.voice.address.unwrap_or_else(own_address);
        let address = SocketAddr::new(ip, config.voice.port);
        let reserve = async || match bind(address).await {
            // This is the address of a router, or of the computer around a container.
            Err(error) if error.kind() == ErrorKind::AddrNotAvailable => {
                let any: IpAddr = match address {
                    SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                    SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
                };
                bind(SocketAddr::new(any, config.voice.port)).await
            }
            result => result,
        };
        let (udp, tcp) = reserve()
            .await
            .map_err(|error| PortError::new(address, &error))?;
        Ok(Self {
            address,
            is_address_set: config.voice.address.is_some(),
            udp: Arc::new(udp),
            tcp,
            connections: HashMap::new(),
            max_connections: 2 * config.lounge.capacity as usize + SPARE_TCP_CONNECTIONS,
            commands: mpsc::unbounded_channel(),
            from_tcp: mpsc::channel(RELAY_BACKLOG),
        })
    }

    /// Where apps send voice and video.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Notes in the log where apps send voice and video. Nobody would find out why it does not work
    /// otherwise.
    pub fn log_address(&self) {
        let (ip, port) = (self.address.ip(), self.address.port());
        tracing::info!("Apps send voice and video to {ip}, port {port}, with UDP and TCP");
        if !self.is_address_set && !is_public(ip) {
            tracing::info!(
                "Voice and video only work in the network of this computer, until \
                 `voice.address` in the config file is its public address"
            );
        }
    }

    /// The way to tell the relay what to do.
    pub fn commands(&self) -> mpsc::UnboundedSender<Command> {
        self.commands.0.clone()
    }

    /// Passes on voices, video and shares for as long as the service runs.
    pub async fn run(mut self) -> ! {
        let mut relay = Relay::new(self.address);
        let mut buffer = [0; MAX_PACKET_BYTES];
        // In a full lounge, sending takes more time than everything else together. So it
        // gets a processor of its own.
        let (to_udp, outgoing) = mpsc::channel(UDP_BACKLOG);
        tokio::spawn(send_all(self.udp.clone(), outgoing));
        loop {
            let next_tick = relay.next_tick();
            let tick_time = next_tick.unwrap_or_else(Instant::now).into();
            tokio::select! {
                // The commands come first, so that nobody hears anything after a
                // connection has ended.
                biased;
                Some(command) = self.commands.1.recv() => relay.handle(command, Instant::now()),
                () = sleep_until(tick_time), if next_tick.is_some() => relay.tick(Instant::now()),
                Some(FromTcp { source, packet }) = self.from_tcp.1.recv() => {
                    let is_welcome = packet.is_some_and(|packet| {
                        relay.receive(Protocol::Tcp, source, &packet, Instant::now())
                    });
                    // Apps know what to say from the start, so this is a stranger or
                    // someone who has left.
                    if !is_welcome {
                        self.connections.remove(&source);
                    }
                }
                result = self.udp.recv_from(&mut buffer) => {
                    // An error is about a packet that was sent before, to someone who is
                    // gone.
                    if let Ok((length, source)) = result {
                        relay.receive(Protocol::Udp, source, &buffer[..length], Instant::now());
                    }
                }
                Ok((stream, source)) = self.tcp.accept(),
                    if self.connections.len() < self.max_connections =>
                {
                    let (sender, outgoing) = mpsc::channel(TCP_BACKLOG);
                    self.connections.insert(source, sender);
                    tokio::spawn(serve(stream, source, self.from_tcp.0.clone(), outgoing));
                }
            }
            let is_udp = |packet: &Transmit| packet.proto == Protocol::Udp;
            let (udp, tcp): (Vec<_>, Vec<_>) = relay.take_outgoing().into_iter().partition(is_udp);
            // Whatever cannot be sent now is lost, as it can be on the way too.
            if !udp.is_empty() {
                let _ = to_udp.try_send(udp);
            }
            for packet in tcp {
                if let Some(connection) = self.connections.get(&packet.destination) {
                    let _ = connection.try_send(packet.contents);
                }
            }
        }
    }
}

/// Sends everything with UDP, for as long as there is a relay.
async fn send_all(socket: Arc<UdpSocket>, mut outgoing: mpsc::Receiver<Vec<Transmit>>) {
    while let Some(packets) = outgoing.recv().await {
        for packet in packets {
            // An error is about someone who is gone.
            let _ = socket.send_to(&packet.contents, packet.destination).await;
        }
    }
}

async fn bind(address: SocketAddr) -> io::Result<(UdpSocket, TcpListener)> {
    // TCP first, because the port is taken for longer there when another copy runs.
    let tcp = TcpListener::bind(address).await?;
    Ok((UdpSocket::bind(address).await?, tcp))
}

/// The address that this computer uses to reach others.
fn own_address() -> IpAddr {
    let find = || {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        // This sends nothing, and only makes the system choose a way. The address is one
        // that belongs to nobody.
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        socket.local_addr()
    };
    let address: io::Result<SocketAddr> = find();
    address.map_or(Ipv4Addr::LOCALHOST.into(), |address| address.ip())
}

/// Whether others on the internet can use an address.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, ..] = address.octets();
            // Some internet providers share an address between their customers. Those have
            // one from here.
            let is_shared = first == 100 && (64..128).contains(&second);
            !(address.is_private() || address.is_loopback() || address.is_link_local() || is_shared)
        }
        IpAddr::V6(address) => {
            !(address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local())
        }
    }
}

/// Keeps a TCP connection going until either side ends it.
async fn serve(
    stream: TcpStream,
    source: SocketAddr,
    incoming: mpsc::Sender<FromTcp>,
    mut outgoing: mpsc::Receiver<DatagramSend>,
) {
    // Sending voice in larger pieces would only make it late. An error means that the
    // connection is gone.
    let _ = stream.set_nodelay(true);
    let (mut reader, mut writer) = stream.into_split();
    let receive = async {
        while let Ok(Ok(packet)) = timeout(TCP_TIMEOUT, read_packet(&mut reader)).await {
            let packet = Some(packet);
            if incoming.send(FromTcp { source, packet }).await.is_err() {
                break;
            }
        }
    };
    let send = async {
        while let Some(packet) = outgoing.recv().await {
            let sent = timeout(TCP_TIMEOUT, write_packet(&mut writer, &packet)).await;
            if !matches!(sent, Ok(Ok(()))) {
                break;
            }
        }
    };
    tokio::select! {
        () = receive => {}
        () = send => {}
    }
    let packet = None;
    let _ = incoming.send(FromTcp { source, packet }).await;
}

/// Reads a packet from a TCP connection, where each one follows its length (RFC 4571).
async fn read_packet(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let length = usize::from(reader.read_u16().await?);
    if length > MAX_PACKET_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut packet = vec![0; length];
    reader.read_exact(&mut packet).await?;
    Ok(packet)
}

async fn write_packet(writer: &mut (impl AsyncWrite + Unpin), packet: &[u8]) -> io::Result<()> {
    let length = u16::try_from(packet.len()).map_err(|_| ErrorKind::InvalidData)?;
    // In one piece, or each packet would travel as two.
    let framed = [&length.to_be_bytes(), packet].concat();
    writer.write_all(&framed).await
}

/// Why the port for voice could not be used, ready to show to the operator.
#[derive(Debug)]
pub struct PortError(String);

impl PortError {
    fn new(address: SocketAddr, error: &io::Error) -> Self {
        Self(format!(
            "Cannot listen for voice on {}, port {}: {error}. These are `voice.address` and \
             `voice.port` in the config file",
            address.ip(),
            address.port()
        ))
    }
}

impl Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for PortError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn packets_keep_their_length_in_a_tcp_connection() {
        let (mut sender, mut receiver) = tokio::io::duplex(64 * 1024);
        let packets = [vec![1, 2, 3], vec![], vec![7; MAX_PACKET_BYTES]];
        for packet in &packets {
            write_packet(&mut sender, packet).await.unwrap();
        }
        for packet in &packets {
            assert_eq!(&read_packet(&mut receiver).await.unwrap(), packet);
        }

        let too_long = vec![0; MAX_PACKET_BYTES + 1];
        write_packet(&mut sender, &too_long).await.unwrap();
        assert!(read_packet(&mut receiver).await.is_err());

        // The connection ends in the middle of a packet.
        let (mut sender, mut receiver) = tokio::io::duplex(64);
        sender.write_all(&[0, 5, 1, 2]).await.unwrap();
        drop(sender);
        assert!(read_packet(&mut receiver).await.is_err());
    }

    #[test]
    fn some_addresses_only_work_in_one_network() {
        for (address, expected) in [
            ("203.0.113.5", true),
            ("100.128.0.1", true),
            ("2001:db8::1", true),
            ("127.0.0.1", false),
            ("10.0.0.7", false),
            ("172.17.0.2", false),
            ("192.168.1.20", false),
            ("169.254.3.4", false),
            ("100.64.0.1", false),
            ("::1", false),
            ("fd00::1", false),
            ("fe80::1", false),
        ] {
            assert_eq!(is_public(address.parse().unwrap()), expected, "{address}");
        }
    }
}
