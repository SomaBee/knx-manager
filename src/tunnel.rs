//! KNXnet/IP tunnelling over plain TCP.
//!
//! Monitoring sends only connection control services. A separate short-lived
//! session issues a targeted Device Descriptor Type 0 read.

use std::{io, net::SocketAddr, time::Duration};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::{mpsc, watch},
    time::{self, Instant},
};

use crate::device::{descriptor_read_cemi, descriptor_response};

const HEADER_LEN: usize = 6;
const MAX_FRAME_LEN: usize = 4096;
const TCP_ROUTE_BACK: [u8; 8] = [8, 2, 0, 0, 0, 0, 0, 0];
const CONNECT_REQUEST: u16 = 0x0205;
const CONNECT_RESPONSE: u16 = 0x0206;
const CONNECTION_STATE_REQUEST: u16 = 0x0207;
const CONNECTION_STATE_RESPONSE: u16 = 0x0208;
const DISCONNECT_REQUEST: u16 = 0x0209;
const DISCONNECT_RESPONSE: u16 = 0x020a;
const TUNNELLING_REQUEST: u16 = 0x0420;
const STATUS_CHANNEL_UNKNOWN: u8 = 0x21;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DESCRIPTOR_TIMEOUT: Duration = Duration::from_secs(5);
const CONTROL_SEND_TIMEOUT: Duration = Duration::from_millis(500);
const EVENT_TIMEOUT: Duration = Duration::from_secs(3);
const DISCONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const HEARTBEAT_RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_ATTEMPTS: u8 = 4;
const INITIAL_RECONNECT_DELAY: Duration = Duration::from_secs(3);
const MAX_RECONNECT_DELAY: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub enum TunnelEvent {
    Connected {
        channel_id: u8,
        individual_address: u16,
    },
    Disconnected {
        error: String,
    },
    Telegram(Vec<u8>),
}

/// Receives cEMI frames from the selected KNXnet/IP tunnel until shutdown.
///
/// The address is requested in the extended connect request and checked
/// against the server's response on every connection.
pub async fn run_tunnel(
    gateway: SocketAddr,
    requested_address: u16,
    events: mpsc::Sender<TunnelEvent>,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    if requested_address == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a dedicated KNX tunnel address must be selected",
        ));
    }

    let mut retry_delay = INITIAL_RECONNECT_DELAY;
    loop {
        let connection = tokio::select! {
            biased;
            () = wait_for_shutdown(&mut shutdown) => return Ok(()),
            () = events.closed() => return Ok(()),
            result = open_tunnel(gateway, requested_address) => result,
        };

        let error = match connection {
            Ok(mut tunnel) => {
                retry_delay = INITIAL_RECONNECT_DELAY;
                match tunnel.monitor(&events, &mut shutdown).await {
                    Ok(()) => {
                        let _ = time::timeout(DISCONNECT_TIMEOUT, tunnel.disconnect()).await;
                        return Ok(());
                    }
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };

        let delivered = publish(
            &events,
            &mut shutdown,
            TunnelEvent::Disconnected {
                error: error.to_string(),
            },
        )
        .await?;
        if !delivered {
            return Ok(());
        }
        if matches!(
            error.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
        ) {
            return Err(error);
        }

        tokio::select! {
            biased;
            () = wait_for_shutdown(&mut shutdown) => return Ok(()),
            () = events.closed() => return Ok(()),
            () = time::sleep(retry_delay) => {}
        }
        retry_delay = (retry_delay * 2).min(MAX_RECONNECT_DELAY);
    }
}

async fn open_tunnel(gateway: SocketAddr, requested_address: u16) -> io::Result<Tunnel<TcpStream>> {
    time::timeout(CONNECT_TIMEOUT, async {
        let stream = TcpStream::connect(gateway).await?;
        stream.set_nodelay(true)?;
        Tunnel::connect(stream, requested_address).await
    })
    .await
    .map_err(|_| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "KNX TCP tunnel connection timed out",
        )
    })?
}

pub(super) async fn read_device_descriptor(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> io::Result<([u8; 2], Vec<u8>)> {
    let tunnel = ManagementTunnel::connect(gateway, tunnel_address).await?;
    descriptor_exchange(tunnel, target, DESCRIPTOR_TIMEOUT).await
}

async fn descriptor_exchange(
    mut tunnel: ManagementTunnel<impl AsyncRead + AsyncWrite + Unpin>,
    target: u16,
    response_timeout: Duration,
) -> io::Result<([u8; 2], Vec<u8>)> {
    let result = tunnel.query_descriptor(target, response_timeout).await;
    let _ = tunnel.close().await;
    result
}

/// A short-lived tunnel reserved for explicitly requested management work.
pub(crate) struct ManagementTunnel<S = TcpStream> {
    tunnel: Tunnel<S>,
    usable: bool,
}

impl ManagementTunnel {
    pub(crate) async fn connect(gateway: SocketAddr, requested_address: u16) -> io::Result<Self> {
        if requested_address & 0xff == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a dedicated KNX tunnel address must be selected",
            ));
        }
        let tunnel = open_tunnel(gateway, requested_address).await?;
        Ok(Self {
            tunnel,
            usable: true,
        })
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> ManagementTunnel<S> {
    pub(crate) fn individual_address(&self) -> u16 {
        self.tunnel.individual_address
    }

    pub(super) async fn read_descriptor(&mut self, target: u16) -> io::Result<([u8; 2], Vec<u8>)> {
        self.query_descriptor(target, DESCRIPTOR_TIMEOUT).await
    }

    async fn query_descriptor(
        &mut self,
        target: u16,
        response_timeout: Duration,
    ) -> io::Result<([u8; 2], Vec<u8>)> {
        let source = self.individual_address();
        self.send_cemi(&descriptor_read_cemi(source, target))
            .await?;
        time::timeout(response_timeout, async {
            loop {
                let cemi = self.receive_cemi().await?;
                if let Some(response) = descriptor_response(&cemi, target, source) {
                    return Ok((response?, cemi));
                }
            }
        })
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "no KNX Device Descriptor Type 0 response from {}",
                    format_address(target)
                ),
            )
        })?
    }

    pub(crate) async fn send_cemi(&mut self, raw_cemi: &[u8]) -> io::Result<()> {
        if !self.usable {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "KNX management tunnel is closed",
            ));
        }
        if raw_cemi.first() != Some(&0x11)
            || !(10..=MAX_FRAME_LEN - HEADER_LEN - 4).contains(&raw_cemi.len())
        {
            return Err(invalid_frame("invalid outbound cEMI L_Data.req"));
        }
        let mut body = Vec::with_capacity(4 + raw_cemi.len());
        body.extend_from_slice(&[4, self.tunnel.channel_id, 0, 0]);
        body.extend_from_slice(raw_cemi);
        let packet = encode_frame(TUNNELLING_REQUEST, &body);
        let result = self.tunnel.stream.write_packet(&packet).await;
        self.usable = result.is_ok();
        result
    }

    pub(crate) async fn receive_cemi(&mut self) -> io::Result<Vec<u8>> {
        if !self.usable {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "KNX management tunnel is closed",
            ));
        }
        let result = self.receive_active_cemi().await;
        self.usable = result.is_ok();
        result
    }

    async fn receive_active_cemi(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let frame = self.tunnel.stream.receive().await?;
            match (frame.service, frame.body.as_slice()) {
                (TUNNELLING_REQUEST, [4, channel, _, _, raw_cemi @ ..])
                    if *channel == self.tunnel.channel_id && !raw_cemi.is_empty() =>
                {
                    return Ok(raw_cemi.to_vec());
                }
                (DISCONNECT_REQUEST, _) => self.tunnel.handle_peer_disconnect(&frame.body).await?,
                _ => {}
            }
        }
    }

    pub(crate) async fn close(mut self) -> io::Result<()> {
        if self.usable {
            time::timeout(DISCONNECT_TIMEOUT, self.tunnel.disconnect())
                .await
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::TimedOut, "KNX tunnel disconnect timed out")
                })?
        } else {
            Ok(())
        }
    }
}

async fn wait_for_shutdown(shutdown: &mut watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|requested| *requested).await;
}

async fn publish(
    events: &mpsc::Sender<TunnelEvent>,
    shutdown: &mut watch::Receiver<bool>,
    event: TunnelEvent,
) -> io::Result<bool> {
    tokio::select! {
        biased;
        () = wait_for_shutdown(shutdown) => Ok(false),
        result = time::timeout(EVENT_TIMEOUT, events.send(event)) => {
            result.map(|sent| sent.is_ok()).map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "KNX monitor event consumer stalled")
            })
        }
    }
}

struct Tunnel<S> {
    stream: FrameStream<S>,
    channel_id: u8,
    individual_address: u16,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Tunnel<S> {
    async fn connect(stream: S, requested_address: u16) -> io::Result<Self> {
        let mut stream = FrameStream::new(stream);
        stream
            .send(ControlFrame::Connect(requested_address))
            .await?;
        let response = stream.receive().await?;
        if response.service != CONNECT_RESPONSE {
            return Err(invalid_frame("expected a KNX connect response"));
        }
        let (channel_id, individual_address) = assigned_address(&response.body)?;
        if individual_address != requested_address {
            // Close this TCP connection immediately if a gateway ignores the
            // slot request. Keep all protocol traffic off the unexpected slot.
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "KNX gateway assigned tunnel {} instead of requested {}",
                    format_address(individual_address),
                    format_address(requested_address)
                ),
            ));
        }
        Ok(Self {
            stream,
            channel_id,
            individual_address,
        })
    }

    async fn monitor(
        &mut self,
        events: &mpsc::Sender<TunnelEvent>,
        shutdown: &mut watch::Receiver<bool>,
    ) -> io::Result<()> {
        if !publish(
            events,
            shutdown,
            TunnelEvent::Connected {
                channel_id: self.channel_id,
                individual_address: self.individual_address,
            },
        )
        .await?
        {
            return Ok(());
        }

        let heartbeat = time::sleep(HEARTBEAT_INTERVAL);
        tokio::pin!(heartbeat);
        let mut attempts = 0;
        let mut last_status = None;

        loop {
            let frame = tokio::select! {
                biased;
                () = wait_for_shutdown(shutdown) => return Ok(()),
                () = events.closed() => return Ok(()),
                () = &mut heartbeat => {
                    if attempts == HEARTBEAT_ATTEMPTS {
                        return Err(last_status.map_or_else(
                            || io::Error::new(io::ErrorKind::TimedOut, "KNX tunnel heartbeat timed out"),
                            |status| status_error("KNX tunnel heartbeat", status)
                        ));
                    }
                    self.stream.send(ControlFrame::ConnectionState(self.channel_id)).await?;
                    attempts += 1;
                    heartbeat.as_mut().reset(Instant::now() + HEARTBEAT_RESPONSE_TIMEOUT);
                    continue;
                }
                frame = self.stream.receive() => frame?,
            };

            match (frame.service, frame.body.as_slice()) {
                // The TCP stream already provides ordered delivery. The
                // sequence and acknowledgement logic is specific to UDP.
                (TUNNELLING_REQUEST, [4, channel, _, _, raw_cemi @ ..])
                    if *channel == self.channel_id && !raw_cemi.is_empty() =>
                {
                    if !publish(events, shutdown, TunnelEvent::Telegram(raw_cemi.to_vec())).await? {
                        return Ok(());
                    }
                }
                (CONNECTION_STATE_RESPONSE, [channel, status])
                    if *channel == self.channel_id && attempts > 0 =>
                {
                    if *status == 0 {
                        attempts = 0;
                        last_status = None;
                        heartbeat
                            .as_mut()
                            .reset(Instant::now() + HEARTBEAT_INTERVAL);
                    } else {
                        last_status = Some(*status);
                        heartbeat.as_mut().reset(Instant::now());
                    }
                }
                (DISCONNECT_REQUEST, _) => self.handle_peer_disconnect(&frame.body).await?,
                _ => {}
            }
        }
    }

    async fn handle_peer_disconnect(&mut self, body: &[u8]) -> io::Result<()> {
        let [channel, 0, hpai @ ..] = body else {
            return Ok(());
        };
        if hpai != TCP_ROUTE_BACK {
            return Ok(());
        }
        let is_our_channel = *channel == self.channel_id;
        let status = if is_our_channel {
            0
        } else {
            STATUS_CHANNEL_UNKNOWN
        };
        self.stream
            .send(ControlFrame::DisconnectResponse {
                channel: *channel,
                status,
            })
            .await?;
        if is_our_channel {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "KNX gateway closed the tunnel",
            ));
        }
        Ok(())
    }

    async fn disconnect(&mut self) -> io::Result<()> {
        self.stream
            .send(ControlFrame::Disconnect(self.channel_id))
            .await?;
        loop {
            let frame = self.stream.receive().await?;
            match (frame.service, frame.body.as_slice()) {
                (DISCONNECT_RESPONSE, [channel, 0]) if *channel == self.channel_id => return Ok(()),
                (DISCONNECT_RESPONSE, [channel, status]) if *channel == self.channel_id => {
                    return Err(status_error("KNX tunnel disconnect", *status));
                }
                _ => {}
            }
        }
    }
}

fn assigned_address(body: &[u8]) -> io::Result<(u8, u16)> {
    let [channel, status, data @ ..] = body else {
        return Err(invalid_frame("truncated KNX connect response"));
    };
    if *status != 0 {
        return Err(status_error("KNX TCP tunnel connection", *status));
    }
    let [8, 2, 0, 0, 0, 0, 0, 0, 4, 4, high, low] = data else {
        return Err(invalid_frame(
            "invalid TCP HPAI or tunnelling connection response data",
        ));
    };
    Ok((*channel, u16::from_be_bytes([*high, *low])))
}

pub(super) fn format_address(raw: u16) -> String {
    format!("{}.{}.{}", raw >> 12, (raw >> 8) & 0x0f, raw & 0xff)
}

fn invalid_frame(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn status_error(operation: &str, status: u8) -> io::Error {
    let (kind, description) = match status {
        0x01 | 0x02 | 0x22 | 0x23 | 0x29 => (
            io::ErrorKind::Unsupported,
            "unsupported tunnel protocol or option",
        ),
        0x24 | 0x25 => (
            io::ErrorKind::ConnectionRefused,
            "no tunnel slots available",
        ),
        0x28 => (
            io::ErrorKind::PermissionDenied,
            "tunnel address not authorized",
        ),
        0x2d => (
            io::ErrorKind::PermissionDenied,
            "address is not a tunnel slot",
        ),
        0x2e => (
            io::ErrorKind::ConnectionRefused,
            "requested tunnel slot in use",
        ),
        _ => (
            io::ErrorKind::ConnectionRefused,
            "gateway rejected the request",
        ),
    };
    io::Error::new(
        kind,
        format!("{operation}: {description} (status 0x{status:02x})"),
    )
}

struct Frame {
    service: u16,
    body: Vec<u8>,
}

struct FrameStream<S> {
    stream: S,
    pending: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> FrameStream<S> {
    fn new(stream: S) -> Self {
        Self {
            stream,
            pending: Vec::new(),
        }
    }

    async fn receive(&mut self) -> io::Result<Frame> {
        loop {
            if let Some(header) = self.pending.get(..HEADER_LEN) {
                if header[..2] != [6, 0x10] {
                    return Err(invalid_frame("unsupported KNXnet/IP header"));
                }
                let length = usize::from(u16::from_be_bytes([header[4], header[5]]));
                if !(HEADER_LEN..=MAX_FRAME_LEN).contains(&length) {
                    return Err(invalid_frame("invalid KNXnet/IP frame length"));
                }
                if let Some(packet) = self.pending.get(..length) {
                    let frame = Frame {
                        service: u16::from_be_bytes([header[2], header[3]]),
                        body: packet[HEADER_LEN..].to_vec(),
                    };
                    self.pending.drain(..length);
                    return Ok(frame);
                }
            }

            // The receive future may be interrupted by the monitor's timer.
            // Tokio's single read is cancellation-safe and prior reads are
            // retained in the stream's persistent buffer.
            let mut chunk = [0; 1024];
            let read = self.stream.read(&mut chunk).await?;
            if read == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "KNX gateway closed the TCP stream",
                ));
            }
            self.pending.extend_from_slice(&chunk[..read]);
        }
    }

    async fn send(&mut self, frame: ControlFrame) -> io::Result<()> {
        self.write_packet(&frame.encode()).await
    }

    async fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        time::timeout(CONTROL_SEND_TIMEOUT, self.stream.write_all(packet))
            .await
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "KNXnet/IP frame write timed out")
            })?
    }
}

enum ControlFrame {
    Connect(u16),
    ConnectionState(u8),
    Disconnect(u8),
    DisconnectResponse { channel: u8, status: u8 },
}

impl ControlFrame {
    fn encode(self) -> Vec<u8> {
        match self {
            Self::Connect(requested_address) => {
                let mut body = [0; 22];
                body[..8].copy_from_slice(&TCP_ROUTE_BACK);
                body[8..16].copy_from_slice(&TCP_ROUTE_BACK);
                let [high, low] = requested_address.to_be_bytes();
                // Extended CRI: length, tunnelling connection, link layer,
                // reserved, dedicated individual address.
                body[16..].copy_from_slice(&[6, 4, 2, 0, high, low]);
                encode_frame(CONNECT_REQUEST, &body)
            }
            Self::ConnectionState(channel) | Self::Disconnect(channel) => {
                let mut body = [0; 10];
                body[0] = channel;
                body[2..].copy_from_slice(&TCP_ROUTE_BACK);
                let service = if matches!(self, Self::ConnectionState(_)) {
                    CONNECTION_STATE_REQUEST
                } else {
                    DISCONNECT_REQUEST
                };
                encode_frame(service, &body)
            }
            Self::DisconnectResponse { channel, status } => {
                encode_frame(DISCONNECT_RESPONSE, &[channel, status])
            }
        }
    }
}

fn encode_frame(service: u16, body: &[u8]) -> Vec<u8> {
    let length = HEADER_LEN + body.len();
    let mut frame = Vec::with_capacity(length);
    frame.extend_from_slice(&[6, 0x10]);
    frame.extend_from_slice(&service.to_be_bytes());
    frame.extend_from_slice(&(length as u16).to_be_bytes());
    frame.extend_from_slice(body);
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    const SLOT: u16 = 0x1103;
    const CHANNEL: u8 = 0x23;
    const EXPECTED_CONNECT: [u8; 28] = [
        6, 0x10, 2, 5, 0, 28, 8, 2, 0, 0, 0, 0, 0, 0, 8, 2, 0, 0, 0, 0, 0, 0, 6, 4, 2, 0, 0x11, 3,
    ];

    fn connect_response(individual_address: u16) -> Vec<u8> {
        let [high, low] = individual_address.to_be_bytes();
        encode_frame(
            CONNECT_RESPONSE,
            &[CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0, 4, 4, high, low],
        )
    }

    #[tokio::test]
    async fn receives_fragmented_and_coalesced_frames_and_only_sends_control() {
        let (connection, mut gateway) = duplex(256);
        let (events, mut receiver) = mpsc::channel(8);
        let (stop, mut shutdown) = watch::channel(false);
        let raw_cemi = [0x29, 0, 0xbc, 0xe0, 0x11, 1, 9, 1, 1, 0, 0x81];
        let gateway_task = async {
            let mut actual_connect = [0; EXPECTED_CONNECT.len()];
            gateway.read_exact(&mut actual_connect).await.unwrap();
            assert_eq!(actual_connect, EXPECTED_CONNECT);

            let response = connect_response(SLOT);
            gateway.write_all(&response[..3]).await.unwrap();
            tokio::task::yield_now().await;
            let other_channel = encode_frame(TUNNELLING_REQUEST, &[4, CHANNEL + 1, 0, 0, 0x29]);
            let mut tunnel_payload = vec![4, CHANNEL, 0, 0];
            tunnel_payload.extend_from_slice(&raw_cemi);
            let telegram = encode_frame(TUNNELLING_REQUEST, &tunnel_payload);
            gateway
                .write_all(&[&response[3..], &other_channel, &telegram].concat())
                .await
                .unwrap();

            let mut actual_disconnect = [0; 16];
            gateway.read_exact(&mut actual_disconnect).await.unwrap();
            assert_eq!(
                actual_disconnect,
                [6, 0x10, 2, 9, 0, 16, CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0]
            );
            gateway
                .write_all(&encode_frame(DISCONNECT_RESPONSE, &[CHANNEL, 0]))
                .await
                .unwrap();
        };

        let tunnel_task = async {
            let mut tunnel = Tunnel::connect(connection, SLOT).await.unwrap();
            tunnel.monitor(&events, &mut shutdown).await.unwrap();
            tunnel.disconnect().await.unwrap();
        };
        let request_shutdown = async {
            assert_eq!(
                receiver.recv().await,
                Some(TunnelEvent::Connected {
                    channel_id: CHANNEL,
                    individual_address: SLOT
                })
            );
            assert_eq!(
                receiver.recv().await,
                Some(TunnelEvent::Telegram(raw_cemi.to_vec()))
            );
            stop.send(true).unwrap();
        };
        time::timeout(Duration::from_secs(1), async {
            tokio::join!(gateway_task, tunnel_task, request_shutdown);
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn rejects_an_unrequested_tunnel_slot() {
        let (connection, mut gateway) = duplex(64);
        let gateway_task = async {
            let mut connect = [0; EXPECTED_CONNECT.len()];
            gateway.read_exact(&mut connect).await.unwrap();
            gateway
                .write_all(&connect_response(SLOT + 1))
                .await
                .unwrap();
            let mut extra = [0];
            assert_eq!(gateway.read(&mut extra).await.unwrap(), 0);
        };
        let tunnel_task = Tunnel::connect(connection, SLOT);
        let ((), result) = time::timeout(Duration::from_secs(1), async {
            tokio::join!(gateway_task, tunnel_task)
        })
        .await
        .unwrap();
        let Err(error) = result else {
            panic!("accepted an unexpected tunnel slot");
        };
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(
            error
                .to_string()
                .contains("1.1.4 instead of requested 1.1.3")
        );
    }

    const DEVICE: u16 = 0x110a;
    const DESCRIPTOR_RESPONSE: [u8; 13] = [
        0x29, 0, 0xbc, 0x60, 0x11, 0x0a, 0x11, 3, 3, 3, 0x40, 7, 0xb0,
    ];

    async fn expect_descriptor_request(gateway: &mut tokio::io::DuplexStream) {
        let mut connect = [0; EXPECTED_CONNECT.len()];
        gateway.read_exact(&mut connect).await.unwrap();
        assert_eq!(connect, EXPECTED_CONNECT);
        gateway.write_all(&connect_response(SLOT)).await.unwrap();
        let mut request = [0; 21];
        gateway.read_exact(&mut request).await.unwrap();
        assert_eq!(
            request,
            [
                6, 0x10, 4, 0x20, 0, 21, 4, CHANNEL, 0, 0, 0x11, 0, 0xbc, 0x60, 0x11, 3, 0x11,
                0x0a, 1, 3, 0
            ]
        );
    }

    async fn expect_descriptor_disconnect(gateway: &mut tokio::io::DuplexStream) {
        let mut disconnect = [0; 16];
        gateway.read_exact(&mut disconnect).await.unwrap();
        assert_eq!(
            disconnect,
            [6, 0x10, 2, 9, 0, 16, CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0]
        );
        gateway
            .write_all(&encode_frame(DISCONNECT_RESPONSE, &[CHANNEL, 0]))
            .await
            .unwrap();
    }

    fn descriptor_indication(channel: u8, cemi: [u8; 13]) -> Vec<u8> {
        let mut body = vec![4, channel, 0, 0];
        body.extend_from_slice(&cemi);
        encode_frame(TUNNELLING_REQUEST, &body)
    }

    #[tokio::test]
    async fn requests_descriptor_on_dedicated_channel_and_ignores_unrelated_responses() {
        let (client, mut gateway) = duplex(256);
        let gateway_task = async {
            expect_descriptor_request(&mut gateway).await;
            let mut unrelated_cemi = DESCRIPTOR_RESPONSE;
            unrelated_cemi[12] = 0xa0;
            gateway
                .write_all(&descriptor_indication(CHANNEL + 1, unrelated_cemi))
                .await
                .unwrap();
            unrelated_cemi[5] += 1;
            gateway
                .write_all(&descriptor_indication(CHANNEL, unrelated_cemi))
                .await
                .unwrap();
            gateway
                .write_all(&descriptor_indication(CHANNEL, DESCRIPTOR_RESPONSE))
                .await
                .unwrap();
            expect_descriptor_disconnect(&mut gateway).await;
        };
        let client_task = async {
            let tunnel = Tunnel::connect(client, SLOT).await.unwrap();
            let management = ManagementTunnel {
                tunnel,
                usable: true,
            };
            descriptor_exchange(management, DEVICE, DESCRIPTOR_TIMEOUT)
                .await
                .unwrap()
        };
        let ((), (descriptor, evidence)) = time::timeout(Duration::from_secs(1), async {
            tokio::join!(gateway_task, client_task)
        })
        .await
        .unwrap();
        assert_eq!(descriptor, [7, 0xb0]);
        assert_eq!(evidence, DESCRIPTOR_RESPONSE);
    }

    #[tokio::test]
    async fn releases_management_channel_when_descriptor_times_out() {
        let (client, mut gateway) = duplex(256);
        let gateway_task = async {
            expect_descriptor_request(&mut gateway).await;
            expect_descriptor_disconnect(&mut gateway).await;
        };
        let client_task = async {
            let tunnel = Tunnel::connect(client, SLOT).await.unwrap();
            let management = ManagementTunnel {
                tunnel,
                usable: true,
            };
            descriptor_exchange(management, DEVICE, Duration::from_millis(5))
                .await
                .unwrap_err()
        };
        let ((), error) = time::timeout(Duration::from_secs(1), async {
            tokio::join!(gateway_task, client_task)
        })
        .await
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("1.1.10"));
    }

    #[tokio::test]
    async fn acknowledges_gateway_closing_management_channel() {
        let (client, mut gateway) = duplex(256);
        let gateway_task = async {
            expect_descriptor_request(&mut gateway).await;
            gateway
                .write_all(&ControlFrame::Disconnect(CHANNEL).encode())
                .await
                .unwrap();
            let mut response = [0; 8];
            gateway.read_exact(&mut response).await.unwrap();
            assert_eq!(response, [6, 0x10, 2, 0x0a, 0, 8, CHANNEL, 0]);
            let mut extra = [0];
            assert_eq!(gateway.read(&mut extra).await.unwrap(), 0);
        };
        let client_task = async {
            let tunnel = Tunnel::connect(client, SLOT).await.unwrap();
            let management = ManagementTunnel {
                tunnel,
                usable: true,
            };
            descriptor_exchange(management, DEVICE, DESCRIPTOR_TIMEOUT)
                .await
                .unwrap_err()
        };
        let ((), error) = time::timeout(Duration::from_secs(1), async {
            tokio::join!(gateway_task, client_task)
        })
        .await
        .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    }

    #[tokio::test]
    async fn reconnects_to_the_same_slot_after_tcp_closes() {
        let gateway = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let listen = gateway.local_addr().unwrap();
        let (events, mut receiver) = mpsc::channel(8);
        let (stop, shutdown) = watch::channel(false);
        let worker = tokio::spawn(run_tunnel(listen, SLOT, events, shutdown));

        time::timeout(Duration::from_secs(8), async {
            let connected = TunnelEvent::Connected {
                channel_id: CHANNEL,
                individual_address: SLOT,
            };
            let (mut first, _) = gateway.accept().await.unwrap();
            let mut request = [0; EXPECTED_CONNECT.len()];
            first.read_exact(&mut request).await.unwrap();
            assert_eq!(request, EXPECTED_CONNECT);
            first.write_all(&connect_response(SLOT)).await.unwrap();
            assert_eq!(receiver.recv().await, Some(connected));
            drop(first);
            assert!(matches!(
                receiver.recv().await,
                Some(TunnelEvent::Disconnected { .. })
            ));

            let (mut second, _) = gateway.accept().await.unwrap();
            second.read_exact(&mut request).await.unwrap();
            assert_eq!(request, EXPECTED_CONNECT);
            second.write_all(&connect_response(SLOT)).await.unwrap();
            assert_eq!(
                receiver.recv().await,
                Some(TunnelEvent::Connected {
                    channel_id: CHANNEL,
                    individual_address: SLOT
                })
            );
            stop.send(true).unwrap();
            let mut disconnect = [0; 16];
            second.read_exact(&mut disconnect).await.unwrap();
            assert_eq!(
                disconnect,
                ControlFrame::Disconnect(CHANNEL).encode().as_slice()
            );
            second
                .write_all(&encode_frame(DISCONNECT_RESPONSE, &[CHANNEL, 0]))
                .await
                .unwrap();
            worker.await.unwrap().unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn interrupted_receive_retains_partial_frame() {
        let (stream, mut gateway) = duplex(64);
        gateway.write_all(&[6, 0x10, 2, 8]).await.unwrap();
        let mut stream = FrameStream::new(stream);
        assert!(
            time::timeout(Duration::from_millis(10), stream.receive())
                .await
                .is_err()
        );
        gateway.write_all(&[0, 8, CHANNEL, 0]).await.unwrap();
        let received = stream.receive().await.unwrap();
        assert_eq!(received.service, CONNECTION_STATE_RESPONSE);
        assert_eq!(received.body, [CHANNEL, 0]);
    }

    #[tokio::test]
    async fn rejects_unbounded_frame_lengths_before_reading_body() {
        let (stream, mut gateway) = duplex(64);
        gateway
            .write_all(&[6, 0x10, 2, 6, 0xff, 0xff])
            .await
            .unwrap();
        let received = FrameStream::new(stream).receive().await;
        assert!(matches!(received, Err(error) if error.kind() == io::ErrorKind::InvalidData));
    }

    #[test]
    fn heartbeat_uses_tcp_route_back_endpoint() {
        assert_eq!(
            ControlFrame::ConnectionState(CHANNEL).encode(),
            [6, 0x10, 2, 7, 0, 16, CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0]
        );
    }
}
