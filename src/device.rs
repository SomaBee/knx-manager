//! Targeted, read-only KNX device identification.

use std::{io, net::SocketAddr};

use serde::Serialize;

use crate::tunnel;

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

/// Reads Device Descriptor Type 0 from one individual address.
///
/// This is an unnumbered T_Data_Individual request. It uses a separate
/// KNXnet/IP TCP connection assigned the requested tunnel address.
pub async fn read_device(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> io::Result<DeviceInfo> {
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
    let (descriptor, response) =
        tunnel::read_device_descriptor(gateway, tunnel_address, target).await?;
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
    Ok(DeviceInfo {
        individual_address: tunnel::format_address(target),
        tunnel_address: tunnel::format_address(tunnel_address),
        descriptor_type: 0,
        mask_version: format!("0x{mask:04x}"),
        medium,
        mask_firmware_type: ((mask >> 8) & 0x0f) as u8,
        mask_firmware_version: ((mask >> 4) & 0x0f) as u8,
        mask_firmware_subcode: (mask & 0x0f) as u8,
        raw_descriptor_hex: hex(&descriptor),
        raw_response_cemi_hex: hex(&response),
    })
}

pub(super) fn descriptor_read_cemi(source: u16, target: u16) -> [u8; 11] {
    let [source_high, source_low] = source.to_be_bytes();
    let [target_high, target_low] = target.to_be_bytes();
    let [apci_high, selector] = DESCRIPTOR_READ;
    [
        L_DATA_REQUEST,
        0,
        STANDARD_LOW_PRIORITY,
        INDIVIDUAL_ADDRESS_SIX_HOPS,
        source_high,
        source_low,
        target_high,
        target_low,
        1,
        apci_high,
        selector,
    ]
}

pub(super) fn descriptor_response(
    raw: &[u8],
    source: u16,
    destination: u16,
) -> Option<io::Result<[u8; 2]>> {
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
    if tpdu.len() != usize::from(*npdu_len) + 1 {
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
}
