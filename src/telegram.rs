use serde::Serialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Decoded,
    #[default]
    Raw,
    Invalid,
}

#[derive(Clone, Debug, Serialize)]
pub struct Payload {
    pub storage: &'static str,
    pub raw_hex: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Telegram {
    pub status: Status,
    pub raw_hex: String,
    pub message_code: Option<u8>,
    pub message_type: Option<&'static str>,
    pub source: Option<String>,
    pub destination: Option<String>,
    pub destination_raw: Option<u16>,
    pub destination_kind: Option<&'static str>,
    pub frame_format: Option<u8>,
    pub priority: Option<&'static str>,
    pub hop_count: Option<u8>,
    pub positive_confirmation: Option<bool>,
    pub tpci: Option<u8>,
    pub service: Option<&'static str>,
    pub apci: Option<u16>,
    pub payload: Option<Payload>,
    pub dpt: Option<String>,
    pub value: Option<Value>,
    pub unit: Option<&'static str>,
    pub detail: Option<String>,
}

impl Telegram {
    fn invalid(mut self, detail: impl Into<String>) -> Self {
        self.status = Status::Invalid;
        self.detail = Some(detail.into());
        self
    }
}

/// Decode a single cEMI frame. Look up a DPT only for an explicitly addressed group value.
pub fn decode(frame: &[u8], group_dpt: impl FnOnce(u16) -> Option<String>) -> Telegram {
    let mut telegram = Telegram {
        raw_hex: hex(frame),
        ..Telegram::default()
    };
    let Some((&code, rest)) = frame.split_first() else {
        return telegram.invalid("Missing cEMI message code");
    };
    telegram.message_code = Some(code);
    telegram.message_type = Some(match code {
        0x29 => "L_Data.ind",
        0x2e => "L_Data.con",
        0x11 => "L_Data.req",
        0x2b => "L_Busmon.ind",
        _ => "Unknown",
    });
    if code != 0x29 && code != 0x2e {
        telegram.detail = Some(format!(
            "cEMI message 0x{code:02x} is preserved as raw data"
        ));
        return telegram;
    }

    // KNX 3/6/3: the additional-information block precedes the L-Data header.
    let Some((&info_len, after_length)) = rest.split_first() else {
        return telegram.invalid("Missing cEMI additional-information length");
    };
    let Some(body) = after_length.get(usize::from(info_len)..) else {
        return telegram.invalid("Truncated cEMI additional-information block");
    };
    let [
        control_one,
        control_two,
        source_high,
        source_low,
        target_high,
        target_low,
        npdu_len,
        tpdu @ ..,
    ] = body
    else {
        return telegram.invalid("Truncated cEMI L-Data header");
    };

    let source = u16::from_be_bytes([*source_high, *source_low]);
    let destination = u16::from_be_bytes([*target_high, *target_low]);
    let group = control_two & 0x80 != 0;
    let frame_format = control_two & 0x0f;
    telegram.source = Some(individual_address(source));
    telegram.destination_raw = Some(destination);
    telegram.frame_format = Some(frame_format);
    if frame_format == 0 {
        telegram.destination_kind = Some(if group { "group" } else { "individual" });
        telegram.destination = Some(if group {
            group_address(destination)
        } else {
            individual_address(destination)
        });
    } else {
        telegram.destination_kind = Some("extended");
    }
    telegram.priority =
        Some(["system", "normal", "urgent", "low"][usize::from((control_one >> 2) & 0x03)]);
    telegram.hop_count = Some((control_two >> 4) & 0x07);
    if code == 0x2e {
        telegram.positive_confirmation = Some(control_one & 0x01 == 0);
    }

    if frame_format != 0 || *npdu_len == 0xff {
        // Extended address formats can use zone addressing, not a project group address.
        telegram.detail = Some("Extended address or length format is preserved as raw data".into());
        return telegram;
    }
    // The cEMI NPDU count excludes the first TPCI/APCI byte in the TPDU.
    let expected = usize::from(*npdu_len) + 1;
    if tpdu.len() != expected {
        return telegram.invalid(format!(
            "L-Data declares {expected} TPDU bytes but contains {}",
            tpdu.len()
        ));
    }
    let transport = tpdu[0] >> 2;
    if tpdu[0] & 0x80 != 0 {
        telegram.tpci = Some(tpdu[0]);
        if tpdu.len() != 1 {
            return telegram.invalid("Control TPDU contains unexpected application data");
        }
        telegram.service = Some("TransportControl");
        return telegram;
    }
    telegram.tpci = Some(transport);
    let Some(&second) = tpdu.get(1) else {
        return telegram.invalid("Data TPDU is missing the second APCI byte");
    };

    let wire_apci = (u16::from(tpdu[0] & 0x03) << 8) | u16::from(second);
    let service_code = wire_apci & 0x03c0;
    // Only unnumbered, untagged group data carries these group value services.
    if !group || destination == 0 || transport != 0 || service_code > 0x0080 {
        telegram.apci = Some(wire_apci);
        telegram.service = Some("Unknown");
        telegram.detail = Some("Application service is preserved as raw data".into());
        return telegram;
    }

    telegram.apci = Some(service_code);
    telegram.service = Some(match service_code {
        0x0000 => "GroupValueRead",
        0x0040 => "GroupValueResponse",
        _ => "GroupValueWrite",
    });
    let inline = second & 0x3f;
    let external = &tpdu[2..];
    if service_code == 0 {
        if !external.is_empty() || inline != 0 {
            return telegram.invalid("GroupValueRead must not carry a value");
        }
        telegram.dpt = group_dpt(destination);
        telegram.status = Status::Decoded;
        return telegram;
    }
    telegram.payload = Some(if external.is_empty() {
        Payload {
            storage: "inline",
            raw_hex: hex(&[inline]),
        }
    } else {
        Payload {
            storage: "external",
            raw_hex: hex(external),
        }
    });
    if !external.is_empty() && inline != 0 {
        return telegram.invalid("External group value has nonzero reserved APCI bits");
    }

    telegram.dpt = group_dpt(destination);
    let Some(dpt) = telegram.dpt.as_deref() else {
        telegram.detail = Some("No DPT is assigned to this group address".into());
        return telegram;
    };
    match decode_value(dpt, inline, external) {
        Ok(Some((value, unit))) => {
            telegram.status = Status::Decoded;
            telegram.value = Some(value);
            telegram.unit = unit;
        }
        Ok(None) => telegram.detail = Some(format!("DPT {dpt} is not decoded yet")),
        Err(reason) => {
            let detail = format!("DPT {dpt}: {reason}");
            return telegram.invalid(detail);
        }
    }
    telegram
}

// Field sizes, value semantics and ranges follow KNX 3/7/2 v02.02.01.
fn decode_value(
    dpt: &str,
    inline: u8,
    external: &[u8],
) -> Result<Option<(Value, Option<&'static str>)>, &'static str> {
    let Some((main, sub)) = dpt.split_once('.') else {
        return Ok(None);
    };
    let (Ok(main), Ok(sub)) = (main.parse::<u16>(), sub.parse::<u16>()) else {
        return Ok(None);
    };
    let decoded = match (main, sub) {
        (1, 1 | 2 | 8 | 9) => {
            if !external.is_empty() || inline > 1 {
                return Err("expected a one-bit value in the APCI field");
            }
            let set = inline == 1;
            let value = match sub {
                8 => json!(if set { "down" } else { "up" }),
                9 => json!(if set { "close" } else { "open" }),
                _ => json!(set),
            };
            (value, None)
        }
        (5, 1 | 10) => {
            let [octet] = external else {
                return Err("expected one external byte");
            };
            if sub == 1 {
                (json!(f64::from(*octet) * 100.0 / 255.0), Some("%"))
            } else {
                (json!(octet), None)
            }
        }
        (9, 1 | 4) => {
            let [high, low] = external else {
                return Err("expected two external bytes");
            };
            let encoded = u16::from_be_bytes([*high, *low]);
            if encoded == 0x7fff {
                return Err("invalid-value sentinel 0x7fff");
            }
            let exponent = (encoded >> 11) & 0x0f;
            let mut mantissa = i32::from(encoded & 0x07ff);
            if encoded & 0x8000 != 0 {
                mantissa -= 0x0800;
            }
            let value = f64::from(mantissa << exponent) / 100.0;
            let (minimum, unit) = if sub == 1 {
                (-273.0, "°C")
            } else {
                (0.0, "lx")
            };
            if value < minimum {
                return Err("value below the specified range");
            }
            (json!(value), Some(unit))
        }
        _ => return Ok(None),
    };
    Ok(Some(decoded))
}

fn individual_address(address: u16) -> String {
    format!(
        "{}.{}.{}",
        address >> 12,
        (address >> 8) & 0x0f,
        address & 0xff
    )
}

fn group_address(address: u16) -> String {
    format!(
        "{}/{}/{}",
        address >> 11,
        (address >> 8) & 0x07,
        address & 0xff
    )
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(char::from(DIGITS[usize::from(byte >> 4)]));
        encoded.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWITCH: &[u8] = &[0x29, 0, 0xbc, 0xe0, 0x11, 0x0a, 0x40, 1, 1, 0, 0x81];
    const SCALING: &[u8] = &[0x29, 0, 0xbc, 0xe0, 0x11, 0x0a, 0x40, 1, 2, 0, 0x40, 0xff];
    const TEMPERATURE: &[u8] = &[
        0x29, 0, 0xbc, 0xe0, 0x11, 0x0a, 0x40, 1, 3, 0, 0x80, 0x87, 0x9c,
    ];

    #[test]
    fn decodes_inline_value_and_addresses() {
        let frame = decode(SWITCH, |address| {
            assert_eq!(address, 0x4001);
            Some("1.001".into())
        });
        assert_eq!(frame.status, Status::Decoded);
        assert_eq!(frame.source.as_deref(), Some("1.1.10"));
        assert_eq!(frame.destination.as_deref(), Some("8/0/1"));
        assert_eq!(frame.service, Some("GroupValueWrite"));
        assert_eq!(frame.priority, Some("low"));
        assert_eq!(frame.hop_count, Some(6));
        assert_eq!(frame.value, Some(json!(true)));
        let payload = frame.payload.unwrap();
        assert_eq!(payload.storage, "inline");
        assert_eq!(payload.raw_hex, "01");
    }

    #[test]
    fn decodes_only_the_assigned_dpt_and_its_expected_storage() {
        let raw = decode(SWITCH, |_| None);
        assert_eq!(raw.status, Status::Raw);
        assert!(raw.value.is_none());
        assert_eq!(raw.payload.unwrap().raw_hex, "01");
        let unknown = decode(SWITCH, |_| Some("1.1200".into()));
        assert_eq!(unknown.status, Status::Raw);
        assert_eq!(unknown.dpt.as_deref(), Some("1.1200"));
        let wrong_storage = decode(SWITCH, |_| Some("5.010".into()));
        assert_eq!(wrong_storage.status, Status::Invalid);
        let scaling = decode(SCALING, |_| Some("5.001".into()));
        assert_eq!(scaling.service, Some("GroupValueResponse"));
        assert_eq!(scaling.payload.unwrap().storage, "external");
        assert_eq!(scaling.value, Some(json!(100.0)));
        assert_eq!(scaling.unit, Some("%"));
        let count = decode(SCALING, |_| Some("5.010".into()));
        assert_eq!(count.value, Some(json!(255)));
        let temperature = decode(TEMPERATURE, |_| Some("9.001".into()));
        assert_eq!(temperature.value, Some(json!(-1.0)));
        assert_eq!(temperature.unit, Some("°C"));
    }

    #[test]
    fn preserves_truncated_and_unknown_frames() {
        let truncated = decode(&SWITCH[..10], |_| panic!("no valid group value"));
        assert_eq!(truncated.status, Status::Invalid);
        assert_eq!(truncated.raw_hex, "2900bce0110a40010100");
        let unknown = decode(&[0x55, 0x02, 0x03], |_| panic!("no known cEMI type"));
        assert_eq!(unknown.status, Status::Raw);
        assert_eq!(unknown.message_code, Some(0x55));
        assert_eq!(unknown.raw_hex, "550203");
        let unknown_apci = [0x29, 0, 0xbc, 0x60, 0x11, 0x0a, 0x11, 1, 1, 3, 0];
        let unknown = decode(&unknown_apci, |_| panic!("not a group service"));
        assert_eq!(unknown.status, Status::Raw);
        assert_eq!(unknown.apci, Some(0x0300));
        assert_eq!(unknown.destination_kind, Some("individual"));

        let mut extended = SWITCH.to_vec();
        extended[3] |= 4;
        let unknown = decode(&extended, |_| {
            panic!("extended addresses are not group addresses")
        });
        assert_eq!(unknown.status, Status::Raw);
        assert_eq!(unknown.frame_format, Some(4));
        assert!(unknown.destination.is_none());
    }

    #[test]
    fn identifies_payload_errors_at_their_layer() {
        let short_out_of_range = [0x29, 0, 0xbc, 0xe0, 0x11, 0x0a, 0x40, 1, 1, 0, 0x82];
        let invalid = decode(&short_out_of_range, |_| Some("1.001".into()));
        assert_eq!(invalid.status, Status::Invalid);
        assert_eq!(invalid.payload.unwrap().raw_hex, "02");
        let mut sentinel = TEMPERATURE.to_vec();
        sentinel[11..].copy_from_slice(&[0x7f, 0xff]);
        let invalid = decode(&sentinel, |_| Some("9.001".into()));
        assert_eq!(invalid.status, Status::Invalid);
        assert_eq!(invalid.payload.unwrap().raw_hex, "7fff");
    }

    #[test]
    fn distinguishes_read_and_confirmation_from_value_changes() {
        let read = [0x29, 0, 0xbc, 0xe0, 0x11, 0x0a, 0x40, 1, 1, 0, 0];
        let frame = decode(&read, |_| Some("1.001".into()));
        assert_eq!(frame.service, Some("GroupValueRead"));
        assert_eq!(frame.status, Status::Decoded);
        assert!(frame.payload.is_none());
        assert!(frame.value.is_none());

        let mut confirmation = vec![0x2e, 4, 4, 2, 0, 0];
        confirmation.extend_from_slice(&SWITCH[2..]);
        confirmation[6] |= 1;
        let frame = decode(&confirmation, |_| None);
        assert_eq!(frame.message_type, Some("L_Data.con"));
        assert_eq!(frame.positive_confirmation, Some(false));
        assert_eq!(frame.destination_raw, Some(0x4001));
    }
}
