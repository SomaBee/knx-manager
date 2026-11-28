//! Targeted, read-only KNX device identification.

use std::{io, net::SocketAddr};

use serde::Serialize;

use crate::tunnel;

#[path = "device_properties.rs"]
mod properties;

const L_DATA_REQUEST: u8 = 0x11;
const L_DATA_INDICATION: u8 = 0x29;
const STANDARD_LOW_PRIORITY: u8 = 0xbc;
const INDIVIDUAL_ADDRESS_SIX_HOPS: u8 = 0x60;
const DESCRIPTOR_READ: [u8; 2] = [0x03, 0x00];
const DESCRIPTOR_RESPONSE_PREFIX: u8 = 0x40;
const UNSUPPORTED_DESCRIPTOR: u8 = 0x3f;

#[derive(Debug, Serialize)]
pub struct DeviceInfo {
    pub individual_address: String,
    pub tunnel_address: String,
    pub descriptor_type: u8,
    pub mask_version: String,
    pub medium: Option<&'static str>,
    pub mask_firmware_type: u8,
    pub mask_firmware_version: u8,
    pub mask_firmware_subcode: u8,
    pub raw_descriptor_hex: String,
    pub raw_response_cemi_hex: String,
}

#[derive(Debug, Serialize)]
pub struct DeviceInspection {
    #[serde(flatten)]
    descriptor: DeviceInfo,
    #[serde(flatten)]
    property_inspection: PropertyInspection,
}

#[derive(Debug, Serialize)]
#[serde(tag = "property_inspection", rename_all = "snake_case")]
enum PropertyInspection {
    Attempted {
        properties: Box<properties::DeviceProperties>,
    },
    NotAttempted {
        property_detail: &'static str,
    },
}

/// Reads Device Descriptor Type 0 from one individual address.
///
/// This is an unnumbered T_Data_Individual request. It uses a separate
/// KNXnet/IP TCP connection assigned the requested tunnel address.
pub async fn read_device(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> io::Result<DeviceInfo> {
    validate_endpoint(gateway, tunnel_address, target)?;
    let (descriptor, response) =
        tunnel::read_device_descriptor(gateway, tunnel_address, target).await?;
    Ok(device_info(tunnel_address, target, descriptor, &response))
}

/// Reads the descriptor and a fixed set of identity and application properties.
///
/// Additional reads use plain connectionless management on TP1. Individual
/// property failures are part of the result once the device descriptor is known.
pub async fn inspect_device(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> io::Result<DeviceInspection> {
    validate_endpoint(gateway, tunnel_address, target)?;
    let mut session = tunnel::ManagementTunnel::connect(gateway, tunnel_address).await?;
    let result = async {
        let (descriptor, response) = session.read_descriptor(target).await?;
        let descriptor = device_info(session.individual_address(), target, descriptor, &response);
        let property_inspection = if descriptor.medium == Some("TP1") {
            PropertyInspection::Attempted {
                properties: Box::new(properties::inspect(&mut session, target).await),
            }
        } else {
            PropertyInspection::NotAttempted {
                property_detail: "Additional plain property reads are currently supported for TP1 device descriptors.",
            }
        };
        Ok(DeviceInspection { descriptor, property_inspection })
    }.await;
    let _ = session.close().await;
    result
}

fn validate_endpoint(gateway: SocketAddr, tunnel_address: u16, target: u16) -> io::Result<()> {
    if !gateway.is_ipv4() || gateway.port() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "KNX device management requires an IPv4 gateway and port",
        ));
    }
    if tunnel_address & 0xff == 0 || target == 0 || tunnel_address == target {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "KNX device management requires a dedicated tunnel slot and a distinct target address",
        ));
    }
    Ok(())
}

fn device_info(
    tunnel_address: u16,
    target: u16,
    descriptor: [u8; 2],
    response: &[u8],
) -> DeviceInfo {
    let mask = u16::from_be_bytes(descriptor);
    let medium = match mask >> 12 {
        0 => Some("TP1"),
        1 => Some("PL110"),
        2 => Some("RF"),
        3 => Some("TP0"),
        4 => Some("PL132"),
        5 => Some("KNX IP"),
        _ => None,
    };
    DeviceInfo {
        individual_address: tunnel::format_address(target),
        tunnel_address: tunnel::format_address(tunnel_address),
        descriptor_type: 0,
        mask_version: format!("0x{mask:04x}"),
        medium,
        mask_firmware_type: ((mask >> 8) & 0x0f) as u8,
        mask_firmware_version: ((mask >> 4) & 0x0f) as u8,
        mask_firmware_subcode: (mask & 0x0f) as u8,
        raw_descriptor_hex: hex(&descriptor),
        raw_response_cemi_hex: hex(response),
    }
}

pub(super) fn descriptor_read_cemi(source: u16, target: u16) -> [u8; 11] {
    let mut request = [0u8; 11];
    request[..9].copy_from_slice(&individual_request_header(source, target, 1));
    request[9..].copy_from_slice(&DESCRIPTOR_READ);
    request
}

fn individual_request_header(source: u16, target: u16, npdu_len: u8) -> [u8; 9] {
    let [source_high, source_low] = source.to_be_bytes();
    let [target_high, target_low] = target.to_be_bytes();
    [
        L_DATA_REQUEST,
        0,
        STANDARD_LOW_PRIORITY,
        INDIVIDUAL_ADDRESS_SIX_HOPS,
        source_high,
        source_low,
        target_high,
        target_low,
        npdu_len,
    ]
}

pub(super) fn descriptor_response(
    raw: &[u8],
    source: u16,
    destination: u16,
) -> Option<io::Result<[u8; 2]>> {
    let (npdu_len, tpdu) = individual_indication(raw, source, destination)?;
    let [0x03, service_and_type, data @ ..] = tpdu else {
        return None;
    };
    if service_and_type & 0xc0 != DESCRIPTOR_RESPONSE_PREFIX {
        return None;
    }
    let descriptor_type = service_and_type & 0x3f;
    if descriptor_type != 0 && descriptor_type != UNSUPPORTED_DESCRIPTOR {
        return None;
    }
    if tpdu.len() != usize::from(npdu_len) + 1 {
        return Some(Err(invalid_descriptor(
            "invalid Device Descriptor response length",
        )));
    }
    if descriptor_type == UNSUPPORTED_DESCRIPTOR || data.is_empty() {
        return Some(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "target declined KNX Device Descriptor Type 0",
        )));
    }
    match data {
        [0xff, 0xff] => Some(Err(invalid_descriptor(
            "target returned the invalid KNX mask version 0xffff",
        ))),
        [high, low] => Some(Ok([*high, *low])),
        _ => Some(Err(invalid_descriptor(
            "Device Descriptor Type 0 must contain two bytes",
        ))),
    }
}

fn individual_indication(raw: &[u8], source: u16, destination: u16) -> Option<(u8, &[u8])> {
    let [L_DATA_INDICATION, additional_info_len, data @ ..] = raw else {
        return None;
    };
    let [
        _,
        control_two,
        source_high,
        source_low,
        dest_high,
        dest_low,
        npdu_len,
        tpdu @ ..,
    ] = data.get(usize::from(*additional_info_len)..)?
    else {
        return None;
    };
    if control_two & 0x8f != 0
        || [*source_high, *source_low] != source.to_be_bytes()
        || [*dest_high, *dest_low] != destination.to_be_bytes()
    {
        return None;
    }
    Some((*npdu_len, tpdu))
}

fn invalid_descriptor(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(output, "{byte:02x}").expect("writing to a string cannot fail");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
        time::{self, Duration},
    };

    const SLOT: u16 = 0x1104;
    const TARGET: u16 = 0x110a;

    #[test]
    fn attributes_unnumbered_descriptor_to_exact_endpoint() {
        let frame = [
            0x29, 2, 0xee, 0, 0xbc, 0x60, 0x11, 0x0a, 0x11, 4, 3, 3, 0x40, 7, 0xb0,
        ];
        assert_eq!(
            descriptor_response(&frame, TARGET, SLOT).unwrap().unwrap(),
            [7, 0xb0]
        );
        assert!(descriptor_response(&frame, TARGET + 1, SLOT).is_none());
        assert!(descriptor_response(&frame, TARGET, SLOT + 1).is_none());

        let mut not_a_response = frame;
        not_a_response[0] = 0x2e;
        assert!(descriptor_response(&not_a_response, TARGET, SLOT).is_none());
        not_a_response[0] = L_DATA_INDICATION;
        not_a_response[11] = 0x43;
        assert!(descriptor_response(&not_a_response, TARGET, SLOT).is_none());
        not_a_response[11] = 0x03;
        not_a_response[5] = 0xe0;
        assert!(descriptor_response(&not_a_response, TARGET, SLOT).is_none());
    }

    #[test]
    fn reports_explicit_rejection_and_malformed_descriptor() {
        let declined = [0x29, 0, 0xbc, 0x60, 0x11, 0x0a, 0x11, 4, 1, 3, 0x7f];
        assert_eq!(
            descriptor_response(&declined, TARGET, SLOT)
                .unwrap()
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
        let truncated = [0x29, 0, 0xbc, 0x60, 0x11, 0x0a, 0x11, 4, 3, 3, 0x40, 7];
        assert_eq!(
            descriptor_response(&truncated, TARGET, SLOT)
                .unwrap()
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[tokio::test]
    async fn inspects_allowlisted_properties_with_partial_results_on_one_tunnel() {
        const CHANNEL: u8 = 5;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = listener.local_addr().unwrap();
        let mock_gateway = async {
            let (mut client, _) = listener.accept().await.unwrap();
            let (service, connect) = receive_packet(&mut client).await;
            assert_eq!(service, 0x0205);
            assert_eq!(&connect[16..], [6, 4, 2, 0, 0x11, 4]);
            send_packet(
                &mut client,
                0x0206,
                &[CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0, 4, 4, 0x11, 4],
            )
            .await;

            let (service, request) = receive_packet(&mut client).await;
            assert_eq!(service, 0x0420);
            assert_eq!(
                request,
                [
                    4, CHANNEL, 0, 0, 0x11, 0, 0xbc, 0x60, 0x11, 4, 0x11, 0x0a, 1, 3, 0
                ]
            );
            send_indication(&mut client, CHANNEL, TARGET, &[3, 0x40, 7, 0xb0]).await;

            expect_property(&mut client, CHANNEL, &[0, 12, 0x10, 1]).await;
            send_indication(
                &mut client,
                CHANNEL + 1,
                TARGET,
                &[3, 0xd6, 0, 12, 0x10, 1, 0xaa, 0xbb],
            )
            .await;
            send_indication(
                &mut client,
                CHANNEL,
                TARGET + 1,
                &[3, 0xd6, 0, 12, 0x10, 1, 0xaa, 0xbb],
            )
            .await;
            send_indication(
                &mut client,
                CHANNEL,
                TARGET,
                &[3, 0xd6, 0, 12, 0x10, 1, 0, 0x83],
            )
            .await;

            expect_property(&mut client, CHANNEL, &[0, 11, 0x10, 1]).await;
            send_indication(&mut client, CHANNEL, TARGET, &[3, 0xd6, 0, 11, 0, 1]).await;
            expect_property(&mut client, CHANNEL, &[0, 9, 0x10, 1]).await;
            // The device does not respond to the firmware revision query.
            expect_property(&mut client, CHANNEL, &[0, 71, 0x10, 0]).await;
            send_indication(
                &mut client,
                CHANNEL,
                TARGET,
                &[3, 0xd6, 0, 71, 0x10, 0, 0, 4],
            )
            .await;
            expect_property(&mut client, CHANNEL, &[0, 71, 0x40, 1]).await;
            // Interface object 2 is the Security Object. Only object 3 may
            // receive the application property requests below.
            send_indication(
                &mut client,
                CHANNEL,
                TARGET,
                &[3, 0xd6, 0, 71, 0x40, 1, 0, 0, 0, 1, 0, 17, 0, 3],
            )
            .await;

            expect_property(&mut client, CHANNEL, &[3, 13, 0x10, 1]).await;
            send_indication(
                &mut client,
                CHANNEL,
                TARGET,
                &[3, 0xd6, 3, 13, 0x10, 1, 0, 0x84, 0x12, 0x34, 0x56],
            )
            .await;
            expect_property(&mut client, CHANNEL, &[3, 5, 0x10, 1]).await;
            send_indication(&mut client, CHANNEL, TARGET, &[3, 0xd6, 3, 5, 0x10, 1, 1]).await;
            expect_property(&mut client, CHANNEL, &[3, 6, 0x10, 1]).await;
            send_indication(
                &mut client,
                CHANNEL,
                TARGET,
                &[3, 0xd6, 3, 6, 0x10, 1, 0xff],
            )
            .await;

            let (service, disconnect) = receive_packet(&mut client).await;
            assert_eq!(service, 0x0209);
            assert_eq!(disconnect, [CHANNEL, 0, 8, 2, 0, 0, 0, 0, 0, 0]);
            send_packet(&mut client, 0x020a, &[CHANNEL, 0]).await;
        };
        let ((), inspection) = time::timeout(Duration::from_secs(4), async {
            tokio::join!(mock_gateway, inspect_device(gateway, SLOT, TARGET))
        })
        .await
        .unwrap();
        let report = serde_json::to_value(inspection.unwrap()).unwrap();
        assert_eq!(report["mask_version"], "0x07b0");
        let properties = &report["properties"];
        assert_eq!(properties["manufacturer_id"]["value"], 0x83);
        assert_eq!(properties["manufacturer_id"]["raw_value_hex"], "0083");
        assert_eq!(properties["serial_number"]["status"], "unavailable");
        assert_eq!(properties["firmware_revision"]["status"], "timed_out");
        let app = &properties["application_programs"][0];
        assert_eq!(app["object_index"], 3);
        assert_eq!(app["version"]["value"]["manufacturer_id"], 0x84);
        assert_eq!(app["version"]["value"]["program_number"], 0x1234);
        assert_eq!(app["version"]["value"]["major"], 5);
        assert_eq!(app["version"]["value"]["minor"], 6);
        assert_eq!(app["load_state"]["value"]["name"], "loaded");
        assert_eq!(app["run_state"]["value"]["code"], 0xff);
        assert!(app["run_state"]["value"]["name"].is_null());
    }

    async fn expect_property(stream: &mut TcpStream, channel: u8, query: &[u8]) {
        let (service, payload) = receive_packet(stream).await;
        assert_eq!(service, 0x0420);
        assert_eq!(
            &payload[..15],
            &[
                4, channel, 0, 0, 0x11, 0, 0xbc, 0x60, 0x11, 4, 0x11, 0x0a, 5, 3, 0xd5
            ]
        );
        assert_eq!(&payload[15..], query);
    }

    async fn send_indication(stream: &mut TcpStream, channel: u8, source: u16, tpdu: &[u8]) {
        let [source_high, source_low] = source.to_be_bytes();
        let mut body = vec![
            4,
            channel,
            0,
            0,
            0x29,
            0,
            0xbc,
            0x60,
            source_high,
            source_low,
            0x11,
            4,
            (tpdu.len() - 1) as u8,
        ];
        body.extend_from_slice(tpdu);
        send_packet(stream, 0x0420, &body).await;
    }

    async fn receive_packet(stream: &mut TcpStream) -> (u16, Vec<u8>) {
        let mut header = [0; 6];
        stream.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..2], [6, 0x10]);
        let length = u16::from_be_bytes([header[4], header[5]]);
        let mut data = vec![0; usize::from(length) - 6];
        stream.read_exact(&mut data).await.unwrap();
        (u16::from_be_bytes([header[2], header[3]]), data)
    }

    async fn send_packet(stream: &mut TcpStream, service: u16, payload: &[u8]) {
        let mut packet = Vec::from([6, 0x10]);
        packet.extend_from_slice(&service.to_be_bytes());
        packet.extend_from_slice(&((6 + payload.len()) as u16).to_be_bytes());
        packet.extend_from_slice(payload);
        stream.write_all(&packet).await.unwrap();
    }
}
