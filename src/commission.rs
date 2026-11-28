use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time;

use crate::monitor::parse_individual_address;
use crate::tunnel::{ManagementTunnel, format_address};

const FACTORY_ADDRESS: u16 = 0xffff;
const SERIAL_READ: [u8; 2] = [0x03, 0xdc];
const SERIAL_RESPONSE: [u8; 2] = [0x03, 0xdd];
const SERIAL_WRITE: [u8; 2] = [0x03, 0xde];
const DESCRIPTOR_READ: [u8; 2] = [0x03, 0x00];
const REQUEST: u8 = 0x11;
const INDICATION: u8 = 0x29;
const CONFIRMATION: u8 = 0x2e;
const GROUP_DESTINATION: u8 = 0x80;
const NORMAL_BROADCAST: u8 = 0x10;

#[derive(Debug)]
pub(crate) struct AddressPlan {
    serial: [u8; 6],
    expected_current: u16,
    target: u16,
}

impl AddressPlan {
    pub(crate) fn new(serial: &str, expected_current: &str, target: &str) -> io::Result<Self> {
        let invalid =
            |error: anyhow::Error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string());
        let expected_current = parse_individual_address(expected_current).map_err(invalid)?;
        let target = parse_individual_address(target).map_err(invalid)?;
        let serial = parse_serial(serial)?;
        if expected_current & 0xff == 0 || target & 0xff == 0 || target == FACTORY_ADDRESS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Diese Operation unterstützt Teilnehmeradressen und keine Koppleradressen. 15.15.255 ist nur als bisherige Adresse zulässig.",
            ));
        }
        if expected_current != FACTORY_ADDRESS && expected_current >> 8 != target >> 8 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Die bisherige und die geplante Adresse müssen auf derselben KNX-Linie liegen.",
            ));
        }
        Ok(Self {
            serial,
            expected_current,
            target,
        })
    }

    fn validate_tunnel(&self, address: u16) -> io::Result<()> {
        if address == FACTORY_ADDRESS
            || address & 0xff == 0
            || address == self.target
            || address == self.expected_current
            || address >> 8 != self.target >> 8
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Die Inbetriebnahme benötigt eine separate Tunneladresse auf der Ziellinie.",
            ));
        }
        Ok(())
    }
}

impl fmt::Display for AddressPlan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "KNX-Seriennummer ")?;
        for octet in self.serial {
            write!(formatter, "{octet:02X}")?;
        }
        write!(
            formatter,
            ": {} → {}",
            format_address(self.expected_current),
            format_address(self.target)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AddressOutcome {
    AlreadyAssigned,
    Verified,
}

/// Execute a serial-number assignment on a known, directly attached plain TP segment.
/// The caller independently confirms the free destination and control of that segment.
pub(crate) async fn program_address(
    gateway: SocketAddr,
    tunnel_address: u16,
    plan: &AddressPlan,
    confirmed_free: bool,
) -> io::Result<AddressOutcome> {
    if !confirmed_free {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Die Verfügbarkeit der Zieladresse auf dem direkt angeschlossenen TP-Segment muss bestätigt sein.",
        ));
    }
    plan.validate_tunnel(tunnel_address)?;
    let _gateway_lock = lock_gateway(gateway)?;
    let mut tunnel = ManagementTunnel::connect(gateway, tunnel_address).await?;
    let source = tunnel.individual_address();
    let result = program_over(
        &mut tunnel,
        source,
        plan,
        Duration::from_secs(2),
        Duration::from_millis(500),
    )
    .await;
    let _ = tunnel.close().await;
    result
}

fn lock_gateway(gateway: SocketAddr) -> io::Result<File> {
    let ip = gateway.ip();
    if !ip.is_ipv4() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Für diese Operation ist ein IPv4-Gateway erforderlich.",
        ));
    }
    let name = format!("knx-manager-program-{ip}-{}.lock", gateway.port());
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(std::env::temp_dir().join(name))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::WouldBlock,
            "Über dieses Gateway läuft bereits eine Adressprogrammierung.",
        ),
        TryLockError::Error(error) => error,
    })?;
    Ok(lock)
}

trait Wire {
    async fn send(&mut self, cemi: &[u8]) -> io::Result<()>;
    async fn receive(&mut self) -> io::Result<Vec<u8>>;
}

impl<S: AsyncRead + AsyncWrite + Unpin> Wire for ManagementTunnel<S> {
    async fn send(&mut self, cemi: &[u8]) -> io::Result<()> {
        self.send_cemi(cemi).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.receive_cemi().await
    }
}

async fn program_over(
    wire: &mut impl Wire,
    source: u16,
    plan: &AddressPlan,
    window: Duration,
    settle: Duration,
) -> io::Result<AddressOutcome> {
    let current = read_serial_address(wire, source, plan.serial, window).await?;
    let current = current.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "Das Gerät hat auf die KNX-Seriennummernabfrage nicht geantwortet.",
        )
    })?;
    if current == plan.target {
        return Ok(AddressOutcome::AlreadyAssigned);
    }
    if current != plan.expected_current {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Die Seriennummer antwortet unter {}, erwartet war {}.",
                format_address(current),
                format_address(plan.expected_current)
            ),
        ));
    }

    check_for_occupant(wire, source, plan.target, window).await?;

    let mut command = [0; 14];
    command[..2].copy_from_slice(&SERIAL_WRITE);
    command[2..8].copy_from_slice(&plan.serial);
    command[8..10].copy_from_slice(&plan.target.to_be_bytes());
    wire.send(&request_cemi(source, None, &command, false))
        .await
        .map_err(uncertain_write)?;

    time::sleep(settle).await;
    let mut last_address = None;
    for _ in 0..2 {
        let readback = read_serial_address(wire, source, plan.serial, window)
            .await
            .map_err(uncertain_write)?;
        if readback == Some(plan.target) {
            return Ok(AddressOutcome::Verified);
        }
        last_address = readback.or(last_address);
    }

    let evidence = match last_address {
        Some(address) => format!(
            "Die Seriennummer antwortete unter {}.",
            format_address(address)
        ),
        None => "Die Seriennummer hat nach der Schreibanforderung nicht geantwortet.".to_owned(),
    };
    Err(uncertain_write(io::Error::new(
        io::ErrorKind::InvalidData,
        evidence,
    )))
}

fn uncertain_write(error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "Schreibanforderung gesendet oder teilweise übertragen. Das Ergebnis ist nicht verifiziert. {error}"
        ),
    )
}

async fn read_serial_address(
    wire: &mut impl Wire,
    source: u16,
    serial: [u8; 6],
    window: Duration,
) -> io::Result<Option<u16>> {
    let mut command = [0; 8];
    command[..2].copy_from_slice(&SERIAL_READ);
    command[2..].copy_from_slice(&serial);
    wire.send(&request_cemi(source, None, &command, true))
        .await?;

    let mut result = None;
    let deadline = time::Instant::now() + window;
    while time::Instant::now() < deadline {
        let Ok(frame) = time::timeout_at(deadline, wire.receive()).await else {
            break;
        };
        let frame = frame?;
        let Some(frame) = LData::parse(&frame) else {
            continue;
        };
        if frame.code == INDICATION
            && frame.group
            && frame.destination == 0
            && frame.control & NORMAL_BROADCAST != 0
            && frame.source != source
            && frame.tpdu.len() == 12
            && frame.tpdu[..2] == SERIAL_RESPONSE
            && frame.tpdu[2..8] == serial
        {
            if result.is_some_and(|previous| previous != frame.source) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Mehrere Adressen antworten für dieselbe KNX-Seriennummer.",
                ));
            }
            result = Some(frame.source);
        }
    }
    Ok(result)
}

async fn check_for_occupant(
    wire: &mut impl Wire,
    source: u16,
    target: u16,
    window: Duration,
) -> io::Result<()> {
    wire.send(&request_cemi(source, Some(target), &DESCRIPTOR_READ, true))
        .await?;
    let mut saw_negative_confirmation = false;
    let deadline = time::Instant::now() + window;
    while time::Instant::now() < deadline {
        let Ok(frame) = time::timeout_at(deadline, wire.receive()).await else {
            break;
        };
        let frame = frame?;
        let Some(frame) = LData::parse(&frame) else {
            continue;
        };
        let same_request = frame.code == CONFIRMATION
            && !frame.group
            && (frame.source == source || frame.source == 0)
            && frame.destination == target
            && frame.tpdu == DESCRIPTOR_READ;
        if (same_request && frame.control & 1 == 0)
            || (frame.code == INDICATION && frame.source == target)
        {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!(
                    "Die Zieladresse {} ist auf dem Bus aktiv.",
                    format_address(target)
                ),
            ));
        }
        saw_negative_confirmation |= same_request;
    }
    if !saw_negative_confirmation {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "Die Adressprüfung hat keine KNX-Linkbestätigung erhalten.",
        ));
    }
    Ok(())
}

fn request_cemi(source: u16, destination: Option<u16>, tpdu: &[u8], repeat: bool) -> Vec<u8> {
    let mut message = Vec::with_capacity(9 + tpdu.len());
    let control = 0x80 | NORMAL_BROADCAST | if repeat { 0x20 } else { 0 };
    // Hop count zero limits this request to the attached segment.
    let addressing = if destination.is_none() {
        GROUP_DESTINATION
    } else {
        0
    };
    message.extend_from_slice(&[REQUEST, 0, control, addressing]);
    message.extend_from_slice(&source.to_be_bytes());
    message.extend_from_slice(&destination.unwrap_or(0).to_be_bytes());
    message.push((tpdu.len() - 1) as u8);
    message.extend_from_slice(tpdu);
    message
}

struct LData<'a> {
    code: u8,
    control: u8,
    group: bool,
    source: u16,
    destination: u16,
    tpdu: &'a [u8],
}

impl<'a> LData<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        let &[code @ (INDICATION | CONFIRMATION), additional, ..] = bytes else {
            return None;
        };
        let &[
            control,
            addressing,
            src_hi,
            src_lo,
            dest_hi,
            dest_lo,
            count,
            ref tpdu @ ..,
        ] = bytes.get(2 + usize::from(additional)..)?
        else {
            return None;
        };
        (addressing & 0x0f == 0 && count != 0xff && tpdu.len() == usize::from(count) + 1).then_some(
            Self {
                code,
                control,
                group: addressing & GROUP_DESTINATION != 0,
                source: u16::from_be_bytes([src_hi, src_lo]),
                destination: u16::from_be_bytes([dest_hi, dest_lo]),
                tpdu,
            },
        )
    }
}

fn parse_serial(input: &str) -> io::Result<[u8; 6]> {
    let digits: Vec<_> = input
        .trim()
        .bytes()
        .filter(|byte| !matches!(byte, b':' | b'-'))
        .collect();
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Die KNX-Seriennummer muss aus sechs Hexadezimalbytes bestehen.",
        )
    };
    if digits.len() != 12 {
        return Err(invalid());
    }
    let mut serial = [0; 6];
    let (pairs, _) = digits.as_chunks::<2>();
    for (octet, pair) in serial.iter_mut().zip(pairs) {
        let high = char::from(pair[0]).to_digit(16).ok_or_else(invalid)?;
        let low = char::from(pair[1]).to_digit(16).ok_or_else(invalid)?;
        *octet = ((high << 4) | low) as u8;
    }
    if serial == [0; 6] || serial == [0xff; 6] {
        return Err(invalid());
    }
    Ok(serial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::future::pending;

    const SOURCE: u16 = 0x1170;
    const CURRENT: u16 = 0x1110;
    const TARGET: u16 = 0x1120;
    const WINDOW: Duration = Duration::from_millis(15);
    const SERIAL: [u8; 6] = [1, 2, 3, 4, 5, 6];
    const READ_FRAME: &[u8] = &[
        0x11, 0, 0xb0, 0x80, 0x11, 0x70, 0, 0, 7, 0x03, 0xdc, 1, 2, 3, 4, 5, 6,
    ];
    const PROBE_FRAME: &[u8] = &[0x11, 0, 0xb0, 0, 0x11, 0x70, 0x11, 0x20, 1, 0x03, 0x00];
    const WRITE_FRAME: &[u8] = &[
        0x11, 0, 0x90, 0x80, 0x11, 0x70, 0, 0, 13, 0x03, 0xde, 1, 2, 3, 4, 5, 6, 0x11, 0x20, 0, 0,
        0, 0,
    ];

    struct SimulatedBus {
        address: u16,
        occupant: bool,
        acknowledge_probe: bool,
        allow_write: bool,
        duplicate_serial: bool,
        outbound: Vec<Vec<u8>>,
        inbound: VecDeque<Vec<u8>>,
    }

    impl SimulatedBus {
        fn new() -> Self {
            Self {
                address: CURRENT,
                occupant: false,
                acknowledge_probe: true,
                allow_write: true,
                duplicate_serial: false,
                outbound: Vec::new(),
                inbound: VecDeque::new(),
            }
        }

        async fn run(&mut self) -> io::Result<AddressOutcome> {
            let plan = AddressPlan::new("01:02:03:04:05:06", "1.1.16", "1.1.32").unwrap();
            program_over(self, SOURCE, &plan, WINDOW, Duration::ZERO).await
        }

        fn response(source: u16, serial: [u8; 6]) -> Vec<u8> {
            let [high, low] = source.to_be_bytes();
            // An indication may carry additional information before its control bytes.
            let mut frame = vec![
                0x29, 3, 0x03, 0x01, 0x00, 0xb0, 0x80, high, low, 0, 0, 11, 0x03, 0xdd,
            ];
            frame.extend_from_slice(&serial);
            frame.extend_from_slice(&[0; 4]);
            frame
        }
    }

    impl Wire for SimulatedBus {
        async fn send(&mut self, cemi: &[u8]) -> io::Result<()> {
            self.outbound.push(cemi.to_vec());
            match cemi {
                READ_FRAME => {
                    self.inbound.push_back(Self::response(0x1111, [2; 6]));
                    self.inbound.push_back(Self::response(self.address, SERIAL));
                    if self.duplicate_serial {
                        self.inbound.push_back(Self::response(0x1112, SERIAL));
                    }
                }
                PROBE_FRAME => {
                    if self.acknowledge_probe {
                        let mut confirmation = PROBE_FRAME.to_vec();
                        confirmation[0] = 0x2e;
                        confirmation[2] = if self.occupant { 0xb0 } else { 0xb1 };
                        self.inbound.push_back(confirmation);
                    }
                }
                WRITE_FRAME => {
                    if self.allow_write {
                        self.address = TARGET;
                    }
                }
                _ => panic!("unexpected or incorrectly encoded cEMI request {cemi:02x?}"),
            }
            Ok(())
        }

        async fn receive(&mut self) -> io::Result<Vec<u8>> {
            match self.inbound.pop_front() {
                Some(frame) => Ok(frame),
                None => pending().await,
            }
        }
    }

    #[tokio::test]
    async fn writes_once_and_verifies_the_serial_at_the_new_source_address() {
        let mut bus = SimulatedBus::new();
        assert_eq!(bus.run().await.unwrap(), AddressOutcome::Verified);
        assert_eq!(
            bus.outbound,
            [READ_FRAME, PROBE_FRAME, WRITE_FRAME, READ_FRAME]
        );

        bus.outbound.clear();
        assert_eq!(bus.run().await.unwrap(), AddressOutcome::AlreadyAssigned);
        assert_eq!(bus.outbound, [READ_FRAME]);
    }

    #[tokio::test]
    async fn leaves_the_bus_unchanged_on_occupied_target_or_inconclusive_probe() {
        for (occupant, acknowledge) in [(true, true), (false, false)] {
            let mut bus = SimulatedBus {
                occupant,
                acknowledge_probe: acknowledge,
                ..SimulatedBus::new()
            };
            assert!(bus.run().await.is_err());
            assert_eq!(bus.outbound, [READ_FRAME, PROBE_FRAME]);
        }
    }

    #[tokio::test]
    async fn leaves_the_bus_unchanged_when_the_serial_matches_multiple_sources() {
        let mut bus = SimulatedBus {
            duplicate_serial: true,
            ..SimulatedBus::new()
        };
        assert_eq!(
            bus.run().await.unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(bus.outbound, [READ_FRAME]);
    }

    #[tokio::test]
    async fn reports_uncertainty_and_does_not_repeat_the_write_when_readback_stays_old() {
        let mut bus = SimulatedBus {
            allow_write: false,
            ..SimulatedBus::new()
        };
        assert!(
            bus.run()
                .await
                .unwrap_err()
                .to_string()
                .contains("nicht verifiziert")
        );
        assert_eq!(
            bus.outbound,
            [READ_FRAME, PROBE_FRAME, WRITE_FRAME, READ_FRAME, READ_FRAME]
        );
    }

    #[test]
    fn validates_plain_same_line_addresses_and_serial_without_connecting() {
        let plan = AddressPlan::new("0102-0304-0506", "15.15.255", "1.1.32").unwrap();
        assert_eq!(plan.serial, SERIAL);
        assert!(plan.validate_tunnel(SOURCE).is_ok());
        assert!(plan.validate_tunnel(TARGET).is_err());
        assert!(plan.validate_tunnel(0x1270).is_err());
        assert!(AddressPlan::new("010203040506", "1.0.5", "1.1.32").is_err());
        assert!(AddressPlan::new("010203040506", "1.1.16", "1.1.0").is_err());
        assert!(AddressPlan::new("000000000000", "1.1.16", "1.1.32").is_err());
        assert!(AddressPlan::new("01020304050?", "1.1.16", "1.1.32").is_err());
    }
}
