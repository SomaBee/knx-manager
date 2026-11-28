//! Connected management transport and table readback for TP1 mask 0x0705.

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

const CONNECT: u8 = 0x80;
const DISCONNECT: u8 = 0x81;
const ACK: u8 = 0xc2;
const NACK: u8 = 0xc3;
const NUMBERED_DATA: u8 = 0x40;
const MEMORY_READ: [u8; 2] = [0x02, 0x00];
const MEMORY_WRITE: [u8; 2] = [0x02, 0x80];
const PROPERTY_READ: [u8; 2] = [0x03, 0xd5];
const PROPERTY_WRITE: [u8; 2] = [0x03, 0xd7];
const BASIC_RESTART: [u8; 2] = [0x03, 0x80];
const PID_DEVICE_CONTROL: u8 = 14;
const DEVICE_CONTROL_VERIFY_MODE: u8 = 0x04;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(4);
const READ_BUDGET: Duration = Duration::from_secs(25);
const MAX_MEMORY_SPAN: usize = 4096;
const MAX_PROPERTY_VALUE: usize = 10;
// Keep management requests and responses within a standard TP1 frame.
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
    let mut session = System7Session::connect(gateway, tunnel_address, target).await?;
    let snapshot = time::timeout(READ_BUDGET, async {
        // Interface object 2, PID_TABLE_REFERENCE, first element.
        let reference = session.read_property(2, 7, 1, 1, 2).await?;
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
            tunnel_address: format_address(session.source),
            mask_version: format!("0x{MASK:04x}"),
            raw_descriptor_response_cemi_hex: hex(&session.descriptor_response),
            group_address_table,
            association_table,
        })
    })
    .await
    .unwrap_or_else(|_| Err(timed_out("System 7 table readback timed out")));
    close_with_result(snapshot, session.close().await)
}

fn close_with_result<T>(result: io::Result<T>, cleanup: io::Result<()>) -> io::Result<T> {
    let value = result?;
    cleanup?;
    Ok(value)
}

pub(crate) struct System7Session {
    tunnel: ManagementTunnel,
    source: u16,
    target: u16,
    descriptor_response: Vec<u8>,
    send_sequence: u8,
    receive_sequence: u8,
    received_data: bool,
    peer_disconnected: bool,
    ready: bool,
    authorized: bool,
    verify_memory_writes: bool,
    optional_memory_echo: Option<(u16, Vec<u8>)>,
}

impl System7Session {
    pub(crate) async fn connect(
        gateway: SocketAddr,
        tunnel_address: u16,
        target: u16,
    ) -> io::Result<Self> {
        if !gateway.is_ipv4() || gateway.port() == 0 || target == 0 || target == tunnel_address {
            return Err(bad_input(
                "System 7 management requires an IPv4 gateway, a dedicated tunnel and a distinct target",
            ));
        }
        let mut tunnel = ManagementTunnel::connect(gateway, tunnel_address).await?;
        let descriptor = tunnel.read_descriptor(target).await.and_then(|(bytes, raw)| {
            let mask = u16::from_be_bytes(bytes);
            if mask != MASK {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("Classic System 7 management requires mask 0x0705. The target reports 0x{mask:04x}"),
                ));
            }
            Ok(raw)
        });
        let descriptor_response = match descriptor {
            Ok(raw) => raw,
            Err(error) => {
                let _ = tunnel.close().await;
                return Err(error);
            }
        };
        let mut session = Self {
            source: tunnel.individual_address(),
            tunnel,
            target,
            descriptor_response,
            send_sequence: 0,
            receive_sequence: 0,
            received_data: false,
            peer_disconnected: false,
            ready: false,
            authorized: false,
            verify_memory_writes: false,
            optional_memory_echo: None,
        };
        let result = async {
            session.send_control(CONNECT).await?;
            session.wait_for_connect().await
        }
        .await;
        if let Err(error) = result {
            let _ = session.close().await;
            return Err(error);
        }
        session.ready = true;
        Ok(session)
    }

    pub(crate) async fn close(mut self) -> io::Result<()> {
        let device_close = if self.peer_disconnected {
            Ok(())
        } else {
            self.send_control(DISCONNECT).await
        };
        close_with_result(device_close, self.tunnel.close().await)
    }

    /// Requests the defined free-access level of an unkeyed System 7 device.
    pub(crate) async fn authorize_free_access(&mut self) -> io::Result<()> {
        self.authorized = false;
        let result = self.request(Query::Authorize).await?;
        if result != [0] {
            return Err(denied(
                "The System 7 device did not grant free-access level 0",
            ));
        }
        self.authorized = true;
        Ok(())
    }

    pub(crate) async fn read_memory(&mut self, address: u16, length: usize) -> io::Result<Vec<u8>> {
        check_memory_span(address, length)?;
        let mut result = Vec::with_capacity(length);
        while result.len() < length {
            let start = address + result.len() as u16;
            let count = (length - result.len()).min(CHUNK_SIZE) as u8;
            result.extend(self.request(Query::Memory(start, count)).await?);
        }
        Ok(result)
    }

    pub(crate) async fn read_property(
        &mut self,
        object: u8,
        pid: u8,
        start: u16,
        elements: u8,
        value_len: usize,
    ) -> io::Result<Vec<u8>> {
        let property = Property::new(
            object,
            pid,
            start,
            elements,
            PropertyLength::Exact(value_len),
        )?;
        self.request(Query::Property(property, None)).await
    }

    pub(crate) async fn read_property_bounded(
        &mut self,
        object: u8,
        pid: u8,
        start: u16,
        elements: u8,
        max_len: usize,
    ) -> io::Result<Vec<u8>> {
        let property = Property::new(
            object,
            pid,
            start,
            elements,
            PropertyLength::Bounded(max_len),
        )?;
        self.request(Query::Property(property, None)).await
    }

    /// Sends a memory write once per chunk and verifies it with independent reads.
    pub(crate) async fn write_memory(&mut self, address: u16, bytes: &[u8]) -> io::Result<()> {
        self.require_authorized()?;
        if self.verify_memory_writes {
            return Err(bad_input(
                "Use a verified write while System 7 verify mode is active",
            ));
        }
        check_memory_span(address, bytes.len())?;
        for (index, chunk) in bytes.chunks(CHUNK_SIZE).enumerate() {
            let start = address + (index * CHUNK_SIZE) as u16;
            self.optional_memory_echo = Some((start, chunk.to_vec()));
            self.request(Query::WriteMemory {
                address: start,
                bytes: chunk,
                verify: false,
            })
            .await?;
            // A write can generate an optional same-address A_Memory_Response.
            // Distinct read coordinates prevent that echo passing as readback.
            let matches = if chunk.len() == 1 {
                let read_start = if start == u16::MAX { start - 1 } else { start };
                let read = self.read_memory(read_start, 2).await?;
                read[usize::from(start - read_start)] == chunk[0]
            } else {
                let split = chunk.len() / 2;
                let (left, right) = chunk.split_at(split);
                let left_back = self.read_memory(start, left.len()).await?;
                let right_back = self.read_memory(start + split as u16, right.len()).await?;
                left_back == left && right_back == right
            };
            self.optional_memory_echo = None;
            if !matches {
                self.ready = false;
                return Err(invalid(&format!(
                    "System 7 memory write readback differs at 0x{start:04x}"
                )));
            }
        }
        Ok(())
    }

    /// Enables the device's write echo for this transport connection. The device clears it on disconnect.
    pub(crate) async fn enable_memory_write_verification(&mut self) -> io::Result<()> {
        self.require_authorized()?;
        if self.verify_memory_writes {
            return Ok(());
        }
        let current = self.read_property(0, PID_DEVICE_CONTROL, 1, 1, 1).await?[0];
        let desired = current | DEVICE_CONTROL_VERIFY_MODE;
        if current != desired {
            let response = self
                .write_property(0, PID_DEVICE_CONTROL, 1, 1, &[desired], 1)
                .await?;
            if response != [desired] {
                self.ready = false;
                return Err(invalid(
                    "System 7 device did not confirm memory write verify mode",
                ));
            }
        }
        self.verify_memory_writes = true;
        Ok(())
    }

    /// Sends each chunk once and requires the response to identify the written bytes exactly.
    pub(crate) async fn write_memory_verified(
        &mut self,
        address: u16,
        bytes: &[u8],
    ) -> io::Result<()> {
        self.require_authorized()?;
        if !self.verify_memory_writes {
            return Err(bad_input("System 7 memory write verify mode is inactive"));
        }
        check_memory_span(address, bytes.len())?;
        for (index, chunk) in bytes.chunks(CHUNK_SIZE).enumerate() {
            self.request(Query::WriteMemory {
                address: address + (index * CHUNK_SIZE) as u16,
                bytes: chunk,
                verify: true,
            })
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn write_property(
        &mut self,
        object: u8,
        pid: u8,
        start: u16,
        elements: u8,
        value: &[u8],
        response_len: usize,
    ) -> io::Result<Vec<u8>> {
        self.require_authorized()?;
        if value.is_empty() || value.len() > MAX_PROPERTY_VALUE {
            return Err(bad_input("Invalid System 7 property write length"));
        }
        let property = Property::new(
            object,
            pid,
            start,
            elements,
            PropertyLength::Exact(response_len),
        )?;
        let result = self.request(Query::Property(property, Some(value))).await?;
        if result.len() != response_len {
            // A stack can echo a load-control record rather than return its
            // state. Only an exact echo permits an independent property read.
            return self.request(Query::Property(property, None)).await;
        }
        Ok(result)
    }

    /// Sends a basic restart once. Only a fresh session can verify the reboot.
    pub(crate) async fn restart(&mut self) -> io::Result<()> {
        self.require_authorized()?;
        self.ready = false;
        // Basic A_Restart can reboot before the device sends a T_ACK.
        let mut restart = BASIC_RESTART;
        self.send_numbered(&mut restart).await
    }

    fn require_authorized(&self) -> io::Result<()> {
        self.check_ready()?;
        if !self.authorized {
            return Err(denied(
                "System 7 write requires granted free-access level 0",
            ));
        }
        Ok(())
    }

    fn check_ready(&self) -> io::Result<()> {
        if !self.ready {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "System 7 session requires a new connection",
            ));
        }
        Ok(())
    }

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
        let mut bytes = self.read_memory(start_address, 1).await?;
        let declared_entries = bytes[0];
        // Both classic tables count two-byte entries. The address table's first
        // entry is its individual address. The end can never exceed 511 bytes.
        let length = 1 + 2 * usize::from(declared_entries);
        if length > 1 {
            bytes.extend(self.read_memory(start_address + 1, length - 1).await?);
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

    async fn request(&mut self, query: Query<'_>) -> io::Result<Vec<u8>> {
        self.check_ready()?;
        // Cancellation or a failed exchange can leave a request in flight.
        // Only a complete attributed response makes the sequence reusable.
        self.ready = false;
        let mut tpdu = query.request();
        self.send_numbered(&mut tpdu).await?;
        let result = time::timeout(RESPONSE_TIMEOUT, self.wait_for_response(&tpdu, query))
            .await
            .unwrap_or_else(|_| Err(timed_out(&format!("System 7 {} timed out", query.label()))));
        self.ready = result.is_ok();
        result
    }

    async fn send_numbered(&mut self, tpdu: &mut [u8]) -> io::Result<()> {
        tpdu[0] |= NUMBERED_DATA | (self.send_sequence << 2);
        self.tunnel
            .send_cemi(&request_frame(self.source, self.target, 0xbc, tpdu))
            .await
    }

    async fn wait_for_response(&mut self, request: &[u8], query: Query<'_>) -> io::Result<Vec<u8>> {
        let mut acknowledged = false;
        let mut answer = matches!(query, Query::WriteMemory { verify: false, .. }).then(Vec::new);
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
                        if self.take_write_echo(frame.tpdu) {
                            continue;
                        }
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

    fn take_write_echo(&mut self, tpdu: &[u8]) -> bool {
        let Some((address, bytes)) = &self.optional_memory_echo else {
            return false;
        };
        let [first, second, high, low, value @ ..] = tpdu else {
            return false;
        };
        let echo = first & 3 == 2
            && *second == (0x40 | bytes.len() as u8)
            && [*high, *low] == address.to_be_bytes()
            && value == bytes;
        if echo {
            self.optional_memory_echo = None;
        }
        echo
    }
}

#[derive(Clone, Copy)]
struct Property {
    object: u8,
    pid: u8,
    start: u16,
    elements: u8,
    length: PropertyLength,
}

#[derive(Clone, Copy)]
enum PropertyLength {
    Exact(usize),
    Bounded(usize),
}

impl Property {
    fn new(
        object: u8,
        pid: u8,
        start: u16,
        elements: u8,
        length: PropertyLength,
    ) -> io::Result<Self> {
        let (PropertyLength::Exact(max_len) | PropertyLength::Bounded(max_len)) = length;
        if !(1..=15).contains(&elements)
            || (start == 0 && elements != 1)
            || u32::from(start) + u32::from(elements) - 1 > 0x0fff
            || !(1..=MAX_PROPERTY_VALUE).contains(&max_len)
        {
            return Err(bad_input(
                "Invalid System 7 property coordinates or response length",
            ));
        }
        Ok(Self {
            object,
            pid,
            start,
            elements,
            length,
        })
    }

    fn response(self, data: &[u8], written: Option<&[u8]>) -> io::Result<Option<Vec<u8>>> {
        let [object, pid, count_and_index, index_low, value @ ..] = data else {
            return Err(invalid("Truncated System 7 property response"));
        };
        let start = u16::from_be_bytes([count_and_index & 0x0f, *index_low]);
        if (*object, *pid, start) != (self.object, self.pid, self.start) {
            return Ok(None);
        }
        let elements = count_and_index >> 4;
        if elements == 0 && value.is_empty() {
            return Err(denied("The device declined the System 7 property request"));
        }
        let size_matches = match self.length {
            PropertyLength::Exact(expected) => value.len() == expected || written == Some(value),
            PropertyLength::Bounded(maximum) => (1..=maximum).contains(&value.len()),
        };
        if elements != self.elements || !size_matches {
            return Err(invalid("Unexpected System 7 property response size"));
        }
        Ok(Some(value.to_vec()))
    }
}

#[derive(Clone, Copy)]
enum Query<'a> {
    Authorize,
    Memory(u16, u8),
    WriteMemory {
        address: u16,
        bytes: &'a [u8],
        verify: bool,
    },
    Property(Property, Option<&'a [u8]>),
}

impl Query<'_> {
    fn label(self) -> String {
        match self {
            Self::Authorize => "free-access authorization".to_owned(),
            Self::Memory(address, _) => format!("memory read at 0x{address:04x}"),
            Self::WriteMemory {
                address, verify, ..
            } => {
                let kind = if verify {
                    "verified memory write"
                } else {
                    "memory write"
                };
                format!("{kind} at 0x{address:04x}")
            }
            Self::Property(property, write) => {
                let operation = if write.is_some() { "write" } else { "read" };
                format!(
                    "property {operation} for object {}, PID {}",
                    property.object, property.pid
                )
            }
        }
    }

    fn request(self) -> Vec<u8> {
        match self {
            Self::Authorize => vec![0x03, 0xd1, 0, 0xff, 0xff, 0xff, 0xff],
            Self::Memory(address, count) => {
                let [high, low] = address.to_be_bytes();
                vec![MEMORY_READ[0], MEMORY_READ[1] | count, high, low]
            }
            Self::WriteMemory { address, bytes, .. } => {
                let [high, low] = address.to_be_bytes();
                let mut request = vec![
                    MEMORY_WRITE[0],
                    MEMORY_WRITE[1] | bytes.len() as u8,
                    high,
                    low,
                ];
                request.extend_from_slice(bytes);
                request
            }
            Self::Property(property, data) => {
                let [first, second] = if data.is_some() {
                    PROPERTY_WRITE
                } else {
                    PROPERTY_READ
                };
                let [index_high, index_low] = property.start.to_be_bytes();
                let mut request = vec![
                    first,
                    second,
                    property.object,
                    property.pid,
                    (property.elements << 4) | index_high,
                    index_low,
                ];
                request.extend_from_slice(data.unwrap_or_default());
                request
            }
        }
    }

    fn response(self, tpdu: &[u8]) -> io::Result<Option<Vec<u8>>> {
        let [first, second, data @ ..] = tpdu else {
            return Err(invalid("Truncated numbered System 7 response"));
        };
        match self {
            Self::Authorize if first & 3 == 3 && *second == 0xd2 => {
                if data.len() != 1 {
                    return Err(invalid("Malformed System 7 authorization response"));
                }
                Ok(Some(data.to_vec()))
            }
            Self::Property(property, written) if first & 3 == 3 && *second == 0xd6 => {
                property.response(data, written)
            }
            Self::Memory(address, count) if first & 3 == 2 && second & 0xc0 == 0x40 => {
                Ok(memory_response(data, second & 0x3f, address, count)?.map(<[u8]>::to_vec))
            }
            Self::WriteMemory {
                address,
                bytes,
                verify: true,
            } if first & 3 == 2 && second & 0xc0 == 0x40 => {
                let response = memory_response(data, second & 0x3f, address, bytes.len() as u8)?;
                match response {
                    Some(value) if value == bytes => Ok(Some(Vec::new())),
                    Some(_) => Err(invalid(&format!(
                        "System 7 memory write verification differs at 0x{address:04x}"
                    ))),
                    None => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }
}

fn memory_response(
    data: &[u8],
    returned_count: u8,
    address: u16,
    count: u8,
) -> io::Result<Option<&[u8]>> {
    let [high, low, value @ ..] = data else {
        return Err(invalid("Truncated System 7 memory response"));
    };
    if [*high, *low] != address.to_be_bytes() {
        return Ok(None);
    }
    if returned_count == 0 && value.is_empty() {
        return Err(denied("The device declined the System 7 memory request"));
    }
    if returned_count != count || value.len() != usize::from(count) {
        return Err(invalid(
            "System 7 memory response length differs from the requested size",
        ));
    }
    Ok(Some(value))
}

fn check_memory_span(address: u16, length: usize) -> io::Result<()> {
    if !(1..=MAX_MEMORY_SPAN).contains(&length)
        || usize::from(address) + length > usize::from(u16::MAX) + 1
    {
        return Err(bad_input("Invalid System 7 memory range"));
    }
    Ok(())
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

fn bad_input(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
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

    async fn authorize(stream: &mut TcpStream, level: u8) {
        expect_request(stream, &[0x43, 0xd1, 0, 0xff, 0xff, 0xff, 0xff]).await;
        indication(stream, DEVICE, &[0xc2]).await;
        indication(stream, DEVICE, &[0x43, 0xd2, level]).await;
        expect_request(stream, &[0xc2]).await;
    }

    async fn verify_mode(stream: &mut TcpStream, flags: u8) -> u8 {
        expect_request(stream, &[0x47, 0xd5, 0, PID_DEVICE_CONTROL, 0x10, 1]).await;
        indication(stream, DEVICE, &[0xc6]).await;
        indication(
            stream,
            DEVICE,
            &[0x47, 0xd6, 0, PID_DEVICE_CONTROL, 0x10, 1, flags],
        )
        .await;
        expect_request(stream, &[0xc6]).await;
        let with_verify = flags | DEVICE_CONTROL_VERIFY_MODE;
        if with_verify == flags {
            return 2;
        }

        expect_request(
            stream,
            &[0x4b, 0xd7, 0, PID_DEVICE_CONTROL, 0x10, 1, with_verify],
        )
        .await;
        indication(stream, DEVICE, &[0xca]).await;
        indication(
            stream,
            DEVICE,
            &[0x4b, 0xd6, 0, PID_DEVICE_CONTROL, 0x10, 1, with_verify],
        )
        .await;
        expect_request(stream, &[0xca]).await;
        3
    }

    #[tokio::test]
    async fn reads_a_bounded_hardware_property_without_weakening_exact_reads() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            expect_request(&mut stream, &[0x43, 0xd5, 0, 78, 0x10, 1]).await;
            indication(&mut stream, DEVICE, &[0xc2]).await;
            indication(&mut stream, DEVICE, &[0x43, 0xd6, 0, 77, 0x10, 1, 0xee]).await;
            expect_request(&mut stream, &[0xc2]).await;
            indication(
                &mut stream,
                DEVICE,
                &[0x47, 0xd6, 0, 78, 0x10, 1, 1, 2, 3, 4, 5, 6],
            )
            .await;
            expect_request(&mut stream, &[0xc6]).await;

            expect_request(&mut stream, &[0x47, 0xd5, 0, 78, 0x10, 1]).await;
            indication(&mut stream, DEVICE, &[0xc6]).await;
            indication(
                &mut stream,
                DEVICE,
                &[0x4b, 0xd6, 0, 78, 0x10, 1, 1, 2, 3, 4, 5, 6],
            )
            .await;
            expect_request(&mut stream, &[0xca]).await;
            detach(&mut stream, true).await;
        };
        let client = async {
            let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                .await
                .unwrap();
            assert_eq!(
                session
                    .read_property_bounded(0, 78, 1, 1, 10)
                    .await
                    .unwrap(),
                [1, 2, 3, 4, 5, 6]
            );
            assert_eq!(
                session
                    .read_property(0, 78, 1, 1, 10)
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            session.close().await.unwrap();
        };
        time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }

    #[test]
    fn bounded_property_rejects_empty_overlong_or_wrong_count_values() {
        let property = Property::new(0, 78, 1, 1, PropertyLength::Bounded(1)).unwrap();
        for data in [
            &[0, 78, 0x10, 1][..],
            &[0, 78, 0x10, 1, 2, 3],
            &[0, 78, 0x20, 1, 2],
        ] {
            assert_eq!(
                property.response(data, None).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[tokio::test]
    async fn verifies_memory_and_property_writes_and_sends_basic_restart_once() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let record = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            authorize(&mut stream, 0).await;
            expect_request(&mut stream, &[0x46, 0x83, 0x44, 0, 0x12, 0x34, 0x56]).await;
            indication(&mut stream, DEVICE ^ 1, &[0xc6]).await;
            indication(&mut stream, DEVICE, &[0xc6]).await;
            expect_request(&mut stream, &[0x4a, 0x01, 0x44, 0]).await;
            // A write response may arrive late and must not verify the write.
            indication(
                &mut stream,
                DEVICE,
                &[0x46, 0x43, 0x44, 0, 0x12, 0x34, 0x56],
            )
            .await;
            expect_request(&mut stream, &[0xc6]).await;
            indication(&mut stream, DEVICE, &[0xca]).await;
            indication(&mut stream, DEVICE, &[0x4a, 0x41, 0x44, 0, 0x12]).await;
            expect_request(&mut stream, &[0xca]).await;
            memory(&mut stream, 3, 0x4401, &[0x34, 0x56]).await;

            let mut property = vec![0x53, 0xd7, 3, 5, 0x10, 1];
            property.extend_from_slice(&record);
            expect_request(&mut stream, &property).await;
            indication(&mut stream, DEVICE, &[0xd2]).await;
            property[1] = 0xd6;
            indication(&mut stream, DEVICE, &property).await;
            expect_request(&mut stream, &[0xd2]).await;
            // Echoing the control record requires a separate state read.
            expect_request(&mut stream, &[0x57, 0xd5, 3, 5, 0x10, 1]).await;
            indication(&mut stream, DEVICE, &[0x57, 0xd6, 3, 5, 0x10, 1, 2]).await;
            expect_request(&mut stream, &[0xd6]).await;
            indication(&mut stream, DEVICE, &[0xd6]).await;
            expect_request(&mut stream, &[0x5b, 0x80]).await;
            detach(&mut stream, true).await;
        };
        let client = async {
            let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                .await
                .unwrap();
            assert_eq!(
                session
                    .write_memory(0x4400, &[0x12])
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            session.authorize_free_access().await.unwrap();
            session
                .write_memory(0x4400, &[0x12, 0x34, 0x56])
                .await
                .unwrap();
            assert_eq!(
                session
                    .write_property(3, 5, 1, 1, &record, 1)
                    .await
                    .unwrap(),
                [2]
            );
            session.restart().await.unwrap();
            assert_eq!(
                session.read_memory(0x4400, 1).await.unwrap_err().kind(),
                io::ErrorKind::NotConnected
            );
            session.close().await.unwrap();
        };
        time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn verify_mode_preserves_flags_and_requires_an_attributed_echo() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            authorize(&mut stream, 0).await;
            assert_eq!(verify_mode(&mut stream, 0x01).await, 3);
            expect_request(&mut stream, &[0x4e, 0x81, 0x47, 0x8a, 0x10]).await;
            indication(&mut stream, DEVICE ^ 1, &[0x4e, 0x41, 0x47, 0x8a, 0x10]).await;
            indication(&mut stream, DEVICE, &[0x4e, 0x41, 0x47, 0x8b, 0x10]).await;
            expect_request(&mut stream, &[0xce]).await;
            indication(&mut stream, DEVICE, &[0x52, 0x41, 0x47, 0x8a, 0x10]).await;
            expect_request(&mut stream, &[0xd2]).await;
            indication(&mut stream, DEVICE, &[0xce]).await;

            // An independent read after the write is still possible.
            expect_request(&mut stream, &[0x52, 0x01, 0x47, 0x8a]).await;
            indication(&mut stream, DEVICE, &[0xd2]).await;
            indication(&mut stream, DEVICE, &[0x56, 0x41, 0x47, 0x8a, 0x10]).await;
            expect_request(&mut stream, &[0xd6]).await;
            detach(&mut stream, true).await;
        };
        let client = async {
            let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                .await
                .unwrap();
            assert_eq!(
                session
                    .enable_memory_write_verification()
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
            session.authorize_free_access().await.unwrap();
            assert_eq!(
                session
                    .write_memory_verified(0x478a, &[0x10])
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            session.enable_memory_write_verification().await.unwrap();
            session.enable_memory_write_verification().await.unwrap();
            assert_eq!(
                session
                    .write_memory(0x478a, &[0x10])
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            session
                .write_memory_verified(0x478a, &[0x10])
                .await
                .unwrap();
            assert_eq!(session.read_memory(0x478a, 1).await.unwrap(), [0x10]);
            session.close().await.unwrap();
        };
        time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn verify_mode_rejects_wrong_bytes_and_a_transport_ack_without_an_echo() {
        for echo in [Some(0x20), None] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let gateway = listener.local_addr().unwrap();
            let server = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                attach_transport(&mut stream).await;
                authorize(&mut stream, 0).await;
                assert_eq!(verify_mode(&mut stream, 0x04).await, 2);
                expect_request(&mut stream, &[0x4a, 0x81, 0x47, 0x8a, 0x10]).await;
                indication(&mut stream, DEVICE, &[0xca]).await;
                if let Some(value) = echo {
                    indication(&mut stream, DEVICE, &[0x4a, 0x41, 0x47, 0x8a, value]).await;
                    expect_request(&mut stream, &[0xca]).await;
                }
                detach(&mut stream, true).await;
            };
            let client = async {
                let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                    .await
                    .unwrap();
                session.authorize_free_access().await.unwrap();
                session.enable_memory_write_verification().await.unwrap();
                let result = time::timeout(
                    Duration::from_millis(500),
                    session.write_memory_verified(0x478a, &[0x10]),
                )
                .await;
                if echo.is_some() {
                    assert_eq!(
                        result.unwrap().unwrap_err().kind(),
                        io::ErrorKind::InvalidData
                    );
                } else {
                    assert!(result.is_err());
                }
                assert_eq!(
                    session.restart().await.unwrap_err().kind(),
                    io::ErrorKind::NotConnected
                );
                session.close().await.unwrap();
            };
            time::timeout(Duration::from_secs(2), async {
                tokio::join!(server, client)
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn mismatched_memory_readback_stops_writes_and_allows_cleanup() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            authorize(&mut stream, 0).await;
            expect_request(&mut stream, &[0x46, 0x81, 0x40, 0, 0x08]).await;
            indication(&mut stream, DEVICE, &[0xc6]).await;
            expect_request(&mut stream, &[0x4a, 2, 0x40, 0]).await;
            indication(&mut stream, DEVICE, &[0xca]).await;
            // Receive sequence 1, independent of the outgoing sequence 2.
            indication(&mut stream, DEVICE, &[0x46, 0x42, 0x40, 0, 0x07, 0x11]).await;
            expect_request(&mut stream, &[0xc6]).await;
            detach(&mut stream, true).await;
        };
        let client = async {
            let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                .await
                .unwrap();
            session.authorize_free_access().await.unwrap();
            let error = session.write_memory(0x4000, &[0x08]).await.unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert!(error.to_string().contains("readback differs"));
            assert_eq!(
                session.restart().await.unwrap_err().kind(),
                io::ErrorKind::NotConnected
            );
            session.close().await.unwrap();
        };
        time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn does_not_repeat_a_write_after_an_uncertain_transport_outcome() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let server = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            attach_transport(&mut stream).await;
            authorize(&mut stream, 0).await;
            expect_request(&mut stream, &[0x46, 0x81, 0x42, 1, 0x03]).await;
            indication(&mut stream, DEVICE ^ 1, &[0xc6]).await;
            indication(&mut stream, DEVICE, &[0x81]).await;
            detach(&mut stream, false).await;
        };
        let client = async {
            let mut session = System7Session::connect(gateway, SLOT, DEVICE)
                .await
                .unwrap();
            session.authorize_free_access().await.unwrap();
            assert_eq!(
                session
                    .write_memory(0x4201, &[0x03])
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::ConnectionAborted
            );
            assert_eq!(
                session
                    .write_memory(0x4201, &[0x03])
                    .await
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::NotConnected
            );
            session.close().await.unwrap();
        };
        time::timeout(Duration::from_secs(2), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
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
