//! Read-only preflight for the classic TP1 System 7 table layout.

use std::{io, net::SocketAddr, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::time;

use crate::{
    monitor::parse_individual_address,
    system7_tables::{
        self, ADDRESS_TABLE_START as ADDRESS_TABLE, ASSOCIATION_TABLE_START as ASSOCIATION_TABLE,
        MASK_VERSION as MASK,
    },
    tunnel::{ManagementTunnel, format_address},
};

const ASSOCIATION_TABLE_LEAD: [u8; 3] = [2, 7, 0x10]; // Object 2, PID_TABLE_REFERENCE.
const CONNECT: u8 = 0x80;
const DISCONNECT: u8 = 0x81;
const ACK: u8 = 0xc2;
const NACK: u8 = 0xc3;
const NUMBERED_DATA: u8 = 0x40;
const MEMORY_READ: [u8; 2] = [0x02, 0x00];
const PROPERTY_READ: [u8; 2] = [0x03, 0xd5];
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(4);
const READ_BUDGET: Duration = Duration::from_secs(25);
// Keep the response within a standard TP1 frame (four TPDU overhead bytes).
const CHUNK_SIZE: usize = 11;

#[derive(Debug, Deserialize, Serialize)]
pub struct TableReadback {
    pub individual_address: String,
    pub tunnel_address: String,
    pub mask_version: String,
    pub raw_descriptor_response_cemi_hex: String,
    pub group_address_table: TableSnapshot,
    pub association_table: TableSnapshot,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TableSnapshot {
    pub start_address: String,
    pub declared_entries: u8,
    pub raw_hex: String,
}

impl TableReadback {
    pub(crate) fn decoded(&self) -> anyhow::Result<system7_tables::DecodedTables> {
        anyhow::ensure!(
            self.mask_version == format!("0x{MASK:04x}"),
            "Unsupported device mask in the table snapshot"
        );
        let addresses = self.group_address_table.bytes(ADDRESS_TABLE)?;
        let associations = self.association_table.bytes(ASSOCIATION_TABLE)?;
        let tables = system7_tables::decode(&addresses, &associations)?;
        anyhow::ensure!(
            tables.individual_address == parse_individual_address(&self.individual_address)?,
            "The table address differs from the snapshot's device address"
        );
        Ok(tables)
    }
}

impl TableSnapshot {
    fn bytes(&self, expected_start: u16) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(
            self.start_address == format!("0x{expected_start:04x}"),
            "Unexpected table start address in the snapshot"
        );
        anyhow::ensure!(
            self.raw_hex.is_ascii(),
            "Expected ASCII hexadecimal table data"
        );
        let hex = self.raw_hex.as_bytes();
        let (pairs, remainder) = hex.as_chunks::<2>();
        anyhow::ensure!(
            remainder.is_empty() && pairs.len() == 1 + 2 * usize::from(self.declared_entries),
            "The hexadecimal table length does not match its declared entries"
        );
        let bytes = pairs
            .iter()
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair)?, 16).map_err(anyhow::Error::from)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        anyhow::ensure!(
            bytes.first() == Some(&self.declared_entries),
            "The table entry count differs from the snapshot header"
        );
        Ok(bytes)
    }
}

/// Captures the declared entries of the two supported System 7 tables.
/// The association table is read only after its reference matches the known layout.
pub async fn read_tables(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> io::Result<TableReadback> {
    if !gateway.is_ipv4() || gateway.port() == 0 || target == 0 || target == tunnel_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "System 7 readback requires an IPv4 gateway, a dedicated tunnel and a distinct target",
        ));
    }
    let mut tunnel = ManagementTunnel::connect(gateway, tunnel_address).await?;
    let source = tunnel.individual_address();
    let snapshot = read_over(&mut tunnel, source, target).await;
    let close = tunnel.close().await;
    close_with_result(snapshot, close)
}

async fn read_over(
    tunnel: &mut ManagementTunnel,
    source: u16,
    target: u16,
) -> io::Result<TableReadback> {
    let (descriptor, response) = tunnel.read_descriptor(target).await?;
    let mask = u16::from_be_bytes(descriptor);
    if mask != MASK {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!(
                "Classic System 7 table readback requires mask 0x0705. The target reports 0x{mask:04x}"
            ),
        ));
    }

    let mut session = Transport {
        tunnel,
        source,
        target,
        send_sequence: 0,
        receive_sequence: 0,
        received_data: false,
        peer_disconnected: false,
    };
    session.send_control(CONNECT).await?;
    let snapshot = time::timeout(READ_BUDGET, async {
        session.wait_for_connect().await?;
        let reference = session.request(Query::AssociationReference).await?;
        if reference != ASSOCIATION_TABLE.to_be_bytes() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                format!(
                    "Unsupported System 7 association table reference 0x{}",
                    hex(&reference)
                ),
            ));
        }
        let group_address_table = session.table(ADDRESS_TABLE).await?;
        let association_table = session.table(ASSOCIATION_TABLE).await?;
        Ok(TableReadback {
            individual_address: format_address(target),
            tunnel_address: format_address(source),
            mask_version: format!("0x{mask:04x}"),
            raw_descriptor_response_cemi_hex: hex(&response),
            group_address_table,
            association_table,
        })
    })
    .await
    .unwrap_or_else(|_| Err(timed_out("System 7 table readback timed out")));
    let cleanup = if session.peer_disconnected {
        Ok(())
    } else {
        session.send_control(DISCONNECT).await
    };
    close_with_result(snapshot, cleanup)
}

fn close_with_result<T>(result: io::Result<T>, cleanup: io::Result<()>) -> io::Result<T> {
    let value = result?;
    cleanup?;
    Ok(value)
}

struct Transport<'a> {
    tunnel: &'a mut ManagementTunnel,
    source: u16,
    target: u16,
    send_sequence: u8,
    receive_sequence: u8,
    received_data: bool,
    peer_disconnected: bool,
}

impl Transport<'_> {
    async fn send_control(&mut self, control: u8) -> io::Result<()> {
        self.tunnel
            .send_cemi(&request_frame(self.source, self.target, 0xb0, &[control]))
            .await
    }

    async fn wait_for_connect(&mut self) -> io::Result<()> {
        time::timeout(RESPONSE_TIMEOUT, async {
            loop {
                let raw = self.tunnel.receive_cemi().await?;
                if let Some(frame) = individual_frame(&raw, 0x2e, self.source, self.target)?
                    && frame.tpdu == [CONNECT]
                {
                    return check_link_confirmation(frame);
                }
                if individual_frame(&raw, 0x29, self.target, self.source)?
                    .is_some_and(|frame| frame.tpdu == [DISCONNECT])
                {
                    return Err(self.peer_disconnected());
                }
            }
        })
        .await
        .unwrap_or_else(|_| Err(timed_out("No link confirmation for System 7 T_Connect")))
    }

    async fn table(&mut self, start_address: u16) -> io::Result<TableSnapshot> {
        let mut bytes = self.request(Query::Memory(start_address, 1)).await?;
        let declared_entries = bytes[0];
        // Both classic tables count two-byte entries. The address table's first
        // entry is its individual address. The end can never exceed 511 bytes.
        let length = 1 + 2 * usize::from(declared_entries);
        while bytes.len() < length {
            let address = start_address + bytes.len() as u16;
            let count = (length - bytes.len()).min(CHUNK_SIZE) as u8;
            let chunk = self.request(Query::Memory(address, count)).await?;
            bytes.extend_from_slice(&chunk);
        }
        if start_address == ADDRESS_TABLE {
            let Some([high, low]) = bytes.get(1..3) else {
                return Err(invalid(
                    "The System 7 address table is missing its individual address",
                ));
            };
            let embedded_address = u16::from_be_bytes([*high, *low]);
            if embedded_address != self.target {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "The System 7 address table identifies {}. The target was {}",
                        format_address(embedded_address),
                        format_address(self.target),
                    ),
                ));
            }
        }
        Ok(TableSnapshot {
            start_address: format!("0x{start_address:04x}"),
            declared_entries,
            raw_hex: hex(&bytes),
        })
    }

    async fn request(&mut self, query: Query) -> io::Result<Vec<u8>> {
        let mut tpdu = query.request();
        tpdu[0] |= NUMBERED_DATA | (self.send_sequence << 2);
        self.tunnel
            .send_cemi(&request_frame(self.source, self.target, 0xbc, &tpdu))
            .await?;
        time::timeout(RESPONSE_TIMEOUT, self.wait_for_response(&tpdu, query))
            .await
            .unwrap_or_else(|_| Err(timed_out(&format!("System 7 {} timed out", query.label()))))
    }

    async fn wait_for_response(&mut self, request: &[u8], query: Query) -> io::Result<Vec<u8>> {
        let mut acknowledged = false;
        let mut answer = None;
        loop {
            let raw = self.tunnel.receive_cemi().await?;
            if let Some(frame) = individual_frame(&raw, 0x2e, self.source, self.target)? {
                if frame.tpdu == request {
                    check_link_confirmation(frame)?;
                }
                continue;
            }
            let Some(frame) = individual_frame(&raw, 0x29, self.target, self.source)? else {
                continue;
            };
            let control = frame.tpdu[0];
            let sequence = (control >> 2) & 0x0f;
            if frame.tpdu == [DISCONNECT] {
                return Err(self.peer_disconnected());
            }
            match control & 0xc3 {
                ACK | NACK if frame.tpdu.len() == 1 && sequence == self.send_sequence => {
                    if control & 0xc3 == NACK {
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionRefused,
                            format!("The device rejected System 7 {} (T_NACK)", query.label()),
                        ));
                    }
                    acknowledged = true;
                }
                _ if control & 0xc0 == NUMBERED_DATA => {
                    if self.received_data
                        && sequence == (self.receive_sequence.wrapping_sub(1) & 0x0f)
                    {
                        self.send_control(ACK | (sequence << 2)).await?;
                    } else if sequence == self.receive_sequence {
                        self.send_control(ACK | (sequence << 2)).await?;
                        self.receive_sequence = next_sequence(sequence);
                        self.received_data = true;
                        if let Some(data) = query.response(frame.tpdu)? {
                            answer = Some(data);
                        }
                    } else {
                        self.send_control(NACK | (sequence << 2)).await?;
                        return Err(invalid("Unexpected System 7 response sequence"));
                    }
                }
                _ => {}
            }
            if acknowledged && let Some(data) = answer.take() {
                self.send_sequence = next_sequence(self.send_sequence);
                return Ok(data);
            }
        }
    }

    fn peer_disconnected(&mut self) -> io::Error {
        self.peer_disconnected = true;
        io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "The System 7 device closed its transport session",
        )
    }
}

#[derive(Clone, Copy)]
enum Query {
    AssociationReference,
    Memory(u16, u8),
}

impl Query {
    fn label(self) -> String {
        match self {
            Self::AssociationReference => "association table reference read".to_owned(),
            Self::Memory(address, _) => format!("table read at 0x{address:04x}"),
        }
    }

    fn request(self) -> Vec<u8> {
        match self {
            Self::AssociationReference => {
                let [object, property, count] = ASSOCIATION_TABLE_LEAD;
                vec![
                    PROPERTY_READ[0],
                    PROPERTY_READ[1],
                    object,
                    property,
                    count,
                    1,
                ]
            }
            Self::Memory(address, count) => {
                let [high, low] = address.to_be_bytes();
                vec![MEMORY_READ[0], MEMORY_READ[1] | count, high, low]
            }
        }
    }

    fn response(self, tpdu: &[u8]) -> io::Result<Option<Vec<u8>>> {
        let [first, second, data @ ..] = tpdu else {
            return Err(invalid("Truncated numbered System 7 response"));
        };
        match self {
            Self::AssociationReference if first & 3 == 3 && *second == 0xd6 => {
                let [2, 7, count_and_index, 1, value @ ..] = data else {
                    return Ok(None);
                };
                if *count_and_index == 0 && value.is_empty() {
                    return Err(denied(
                        "The device declined the System 7 association table reference read",
                    ));
                }
                if *count_and_index != ASSOCIATION_TABLE_LEAD[2] || value.len() != 2 {
                    return Err(invalid("Malformed System 7 association table reference"));
                }
                Ok(Some(value.to_vec()))
            }
            Self::Memory(address, count) if first & 3 == 2 && second & 0xc0 == 0x40 => {
                let [high, low, value @ ..] = data else {
                    return Err(invalid("Truncated System 7 memory response"));
                };
                if [*high, *low] != address.to_be_bytes() {
                    return Ok(None);
                }
                let returned_count = second & 0x3f;
                if returned_count == 0 && value.is_empty() {
                    return Err(denied("The device declined the System 7 table read"));
                }
                if returned_count != count || value.len() != usize::from(count) {
                    return Err(invalid(
                        "System 7 memory response length differs from the requested size",
                    ));
                }
                Ok(Some(value.to_vec()))
            }
            _ => Ok(None),
        }
    }
}

fn next_sequence(sequence: u8) -> u8 {
    (sequence + 1) & 0x0f
}

fn request_frame(source: u16, target: u16, control: u8, tpdu: &[u8]) -> Vec<u8> {
    let [source_high, source_low] = source.to_be_bytes();
    let [target_high, target_low] = target.to_be_bytes();
    let mut frame = vec![
        0x11,
        0,
        control,
        0x60,
        source_high,
        source_low,
        target_high,
        target_low,
        (tpdu.len() - 1) as u8,
    ];
    frame.extend_from_slice(tpdu);
    frame
}

struct IndividualFrame<'a> {
    control: u8,
    tpdu: &'a [u8],
}

fn individual_frame(
    raw: &[u8],
    message_code: u8,
    source: u16,
    target: u16,
) -> io::Result<Option<IndividualFrame<'_>>> {
    let [code, additional_info_len, data @ ..] = raw else {
        return Ok(None);
    };
    if *code != message_code {
        return Ok(None);
    }
    let Some(
        [
            control,
            ctrl2,
            source_high,
            source_low,
            target_high,
            target_low,
            len,
            tpdu @ ..,
        ],
    ) = data.get(usize::from(*additional_info_len)..)
    else {
        return Ok(None);
    };
    if ctrl2 & 0x8f != 0
        || [*source_high, *source_low] != source.to_be_bytes()
        || [*target_high, *target_low] != target.to_be_bytes()
    {
        return Ok(None);
    }
    if tpdu.len() != usize::from(*len) + 1 {
        return Err(invalid("Invalid System 7 cEMI data length"));
    }
    Ok(Some(IndividualFrame {
        control: *control,
        tpdu,
    }))
}

fn check_link_confirmation(frame: IndividualFrame<'_>) -> io::Result<()> {
    if frame.control & 1 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionRefused,
            "Negative System 7 cEMI link confirmation",
        ));
    }
    Ok(())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn denied(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn timed_out(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, message)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("writing to String cannot fail");
    }
    output
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    use super::*;

    const SLOT: u16 = 0x1105;
    const DEVICE: u16 = 0x1120;
    const CHANNEL: u8 = 9;

    async fn read_packet(stream: &mut TcpStream) -> (u16, Vec<u8>) {
        let mut header = [0; 6];
        stream.read_exact(&mut header).await.unwrap();
        assert_eq!(header[..2], [6, 0x10]);
        let service = u16::from_be_bytes([header[2], header[3]]);
        let mut body = vec![0; usize::from(u16::from_be_bytes([header[4], header[5]])) - 6];
        stream.read_exact(&mut body).await.unwrap();
        (service, body)
    }

    async fn write_packet(stream: &mut TcpStream, service: u16, body: &[u8]) {
        let [service_high, service_low] = service.to_be_bytes();
        let [length_high, length_low] = ((body.len() + 6) as u16).to_be_bytes();
        let mut bytes = vec![6, 0x10, service_high, service_low, length_high, length_low];
        bytes.extend_from_slice(body);
        stream.write_all(&bytes).await.unwrap();
    }

    async fn send_cemi(stream: &mut TcpStream, cemi: &[u8]) {
        let mut body = vec![4, CHANNEL, 0, 0];
        body.extend_from_slice(cemi);
        write_packet(stream, 0x0420, &body).await;
    }

    async fn indication(stream: &mut TcpStream, from: u16, tpdu: &[u8]) {
        let mut frame = request_frame(from, SLOT, 0xbc, tpdu);
        frame[0] = 0x29;
        send_cemi(stream, &frame).await;
    }

    async fn expect_request(stream: &mut TcpStream, tpdu: &[u8]) -> Vec<u8> {
        let (service, body) = read_packet(stream).await;
        assert_eq!(service, 0x0420);
        assert_eq!(body[..4], [4, CHANNEL, 0, 0]);
        let control = if tpdu.len() == 1 { 0xb0 } else { 0xbc };
        assert_eq!(&body[4..], request_frame(SLOT, DEVICE, control, tpdu));
        body[4..].to_vec()
    }

    async fn attach(stream: &mut TcpStream, mask: [u8; 2]) {
        let (service, _) = read_packet(stream).await;
        assert_eq!(service, 0x0205);
        write_packet(
            stream,
            0x0206,
            &[CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0, 4, 4, 0x11, 5],
        )
        .await;
        expect_request(stream, &[3, 0]).await;
        indication(stream, DEVICE, &[3, 0x40, mask[0], mask[1]]).await;
    }

    async fn attach_transport(stream: &mut TcpStream) {
        attach(stream, [7, 5]).await;
        let mut confirmation = expect_request(stream, &[0x80]).await;
        confirmation[0] = 0x2e;
        send_cemi(stream, &confirmation).await;
    }

    async fn detach(stream: &mut TcpStream, transport: bool) {
        if transport {
            expect_request(stream, &[0x81]).await;
        }
        let (service, body) = read_packet(stream).await;
        assert_eq!(service, 0x0209);
        assert_eq!(body[0], CHANNEL);
        write_packet(stream, 0x020a, &[CHANNEL, 0]).await;
    }

    async fn reference(stream: &mut TcpStream, address: [u8; 2]) {
        expect_request(stream, &[0x43, 0xd5, 2, 7, 0x10, 1]).await;
        indication(
            stream,
            DEVICE,
            &[0x43, 0xd6, 2, 7, 0x10, 1, address[0], address[1]],
        )
        .await;
        // Application data and transport acknowledgment may be delivered in either order.
        expect_request(stream, &[0xc2]).await;
        indication(stream, DEVICE, &[0xc2]).await;
    }

    async fn memory(stream: &mut TcpStream, seq: u8, address: u16, bytes: &[u8]) {
        let [high, low] = address.to_be_bytes();
        let count = bytes.len() as u8;
        let sequence_bits = seq << 2;
        expect_request(stream, &[0x42 | sequence_bits, count, high, low]).await;
        indication(stream, DEVICE ^ 1, &[0xc2 | sequence_bits]).await;
        indication(stream, DEVICE, &[0xc2 | sequence_bits]).await;
        let mut response = vec![0x42 | sequence_bits, 0x40 | count, high, low];
        response.extend_from_slice(bytes);
        indication(stream, DEVICE, &response).await;
        expect_request(stream, &[0xc2 | sequence_bits]).await;
    }

    #[tokio::test]
    async fn reads_declared_entries_then_closes_both_sessions() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            reference(&mut stream, [0x42, 1]).await;
            memory(&mut stream, 1, 0x4000, &[6]).await;
            memory(
                &mut stream,
                2,
                0x4001,
                &[0x11, 0x20, 0, 1, 0, 2, 0, 3, 0, 4, 0],
            )
            .await;
            memory(&mut stream, 3, 0x400c, &[5]).await;
            memory(&mut stream, 4, 0x4201, &[2]).await;
            memory(&mut stream, 5, 0x4202, &[4, 98, 5, 60]).await;
            detach(&mut stream, true).await;
        };
        let (_, result) = time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, read_tables(gateway, SLOT, DEVICE))
        })
        .await
        .unwrap();
        let result = result.unwrap();
        assert_eq!(
            result.group_address_table.raw_hex,
            "06112000010002000300040005"
        );
        assert_eq!(result.association_table.raw_hex, "020462053c");
    }

    #[tokio::test]
    async fn rejects_an_unsupported_mask_without_transport_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach(&mut stream, [7, 0xb0]).await;
            detach(&mut stream, false).await;
        };
        let (_, result) = time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, read_tables(gateway, SLOT, DEVICE))
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
    }

    #[tokio::test]
    async fn rejects_an_unknown_table_pointer_without_reading_memory() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            reference(&mut stream, [0x43, 0]).await;
            detach(&mut stream, true).await;
        };
        let (_, result) = time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, read_tables(gateway, SLOT, DEVICE))
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
    }

    #[tokio::test]
    async fn rejects_a_table_for_a_different_device() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            reference(&mut stream, [0x42, 1]).await;
            memory(&mut stream, 1, 0x4000, &[1]).await;
            memory(&mut stream, 2, 0x4001, &[0x11, 0x21]).await;
            detach(&mut stream, true).await;
        };
        let (_, result) = time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, read_tables(gateway, SLOT, DEVICE))
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn closes_sessions_on_transport_nack() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            expect_request(&mut stream, &[0x43, 0xd5, 2, 7, 0x10, 1]).await;
            indication(&mut stream, DEVICE, &[0xc3]).await;
            detach(&mut stream, true).await;
        };
        let (_, result) = time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, read_tables(gateway, SLOT, DEVICE))
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
    }

    #[test]
    fn validates_frame_endpoint_flags_and_length() {
        let mut frame = request_frame(DEVICE, SLOT, 0xbc, &[0x42, 0x41, 0x40, 0, 6]);
        frame[0] = 0x29;
        assert!(
            individual_frame(&frame, 0x29, DEVICE, SLOT)
                .unwrap()
                .is_some()
        );
        frame[3] |= 0x80;
        assert!(
            individual_frame(&frame, 0x29, DEVICE, SLOT)
                .unwrap()
                .is_none()
        );
        frame[3] &= 0x7f;
        frame[8] += 1;
        assert!(individual_frame(&frame, 0x29, DEVICE, SLOT).is_err());
    }

    #[test]
    fn attributes_memory_response_to_requested_address_and_count() {
        let query = Query::Memory(ADDRESS_TABLE, 1);
        assert!(query.response(&[0x42, 0x41, 0x42, 1, 6]).unwrap().is_none());
        assert!(query.response(&[0x42, 0x42, 0x40, 0, 6]).is_err());
        assert_eq!(
            query.response(&[0x42, 0x41, 0x40, 0, 6]).unwrap(),
            Some(vec![6])
        );
    }
}
