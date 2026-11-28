//! Bounded connectionless identification reads for plain TP1 devices.

use std::time::Duration;

use serde::Serialize;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::{self, Instant},
};

use super::{hex, individual_indication, individual_request_header};
use crate::tunnel::ManagementTunnel;

const DEVICE_OBJECT: u8 = 0;
const APPLICATION_OBJECT_TYPE: u16 = 3;
const PID_LOAD_STATE: u8 = 5;
const PID_RUN_STATE: u8 = 6;
const PID_FIRMWARE_REVISION: u8 = 9;
const PID_SERIAL_NUMBER: u8 = 11;
const PID_MANUFACTURER_ID: u8 = 12;
const PID_PROGRAM_VERSION: u8 = 13;
const PID_IO_LIST: u8 = 71;
const MAX_INTERFACE_OBJECTS: u16 = 32;
const MAX_APPLICATION_OBJECTS: usize = 8;
const IO_LIST_PAGE_SIZE: u8 = 4;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(1);
const INSPECTION_BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize)]
pub(super) struct DeviceProperties {
    manufacturer_id: PropertyRead<u16>,
    serial_number: PropertyRead<String>,
    firmware_revision: PropertyRead<u8>,
    interface_objects: InterfaceObjects,
    application_programs: Vec<ApplicationProgram>,
    application_programs_truncated: bool,
}

#[derive(Debug, Serialize)]
struct InterfaceObjects {
    reported_count: PropertyRead<u16>,
    pages: Vec<PropertyRead<Vec<u16>>>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct ApplicationProgram {
    object_index: u8,
    version: PropertyRead<ApplicationVersion>,
    load_state: PropertyRead<State>,
    run_state: PropertyRead<State>,
}

#[derive(Debug, Serialize)]
struct ApplicationVersion {
    manufacturer_id: u16,
    program_number: u16,
    version_byte: u8,
    major: u8,
    minor: u8,
}

#[derive(Debug, Serialize)]
struct State {
    code: u8,
    name: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct PropertyQuery {
    object_index: u8,
    property_id: u8,
    start_index: u16,
    number_of_elements: u8,
    #[serde(skip)]
    element_width: u8,
}

#[derive(Debug, Serialize)]
struct PropertyRead<T> {
    #[serde(flatten)]
    query: PropertyQuery,
    #[serde(flatten)]
    outcome: PropertyOutcome<T>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum PropertyOutcome<T> {
    Read {
        value: T,
        raw_value_hex: String,
        raw_response_cemi_hex: String,
    },
    Unavailable {
        raw_response_cemi_hex: String,
    },
    TimedOut,
    InvalidResponse {
        detail: &'static str,
        raw_response_cemi_hex: String,
    },
    TransportError {
        detail: String,
    },
    NotRead {
        detail: &'static str,
    },
}

impl<T> PropertyRead<T> {
    fn value(&self) -> Option<&T> {
        match &self.outcome {
            PropertyOutcome::Read { value, .. } => Some(value),
            _ => None,
        }
    }
}

pub(super) async fn inspect(
    tunnel: &mut ManagementTunnel<impl AsyncRead + AsyncWrite + Unpin>,
    target: u16,
) -> DeviceProperties {
    let source = tunnel.individual_address();
    let mut reader = PropertyReader {
        tunnel,
        target,
        source,
        expires: Instant::now() + INSPECTION_BUDGET,
    };
    let manufacturer_id = reader
        .read(
            PropertyQuery::scalar(DEVICE_OBJECT, PID_MANUFACTURER_ID, 2),
            be_u16,
        )
        .await;
    let serial_number = reader
        .read(
            PropertyQuery::scalar(DEVICE_OBJECT, PID_SERIAL_NUMBER, 6),
            hex,
        )
        .await;
    let firmware_revision = reader
        .read(
            PropertyQuery::scalar(DEVICE_OBJECT, PID_FIRMWARE_REVISION, 1),
            |value| value[0],
        )
        .await;
    let interface_objects = reader.interface_objects().await;

    let mut application_programs = Vec::new();
    let mut application_programs_truncated = false;
    for page in &interface_objects.pages {
        let Some(types) = page.value() else { break };
        for (offset, &object_type) in types.iter().enumerate() {
            if object_type != APPLICATION_OBJECT_TYPE {
                continue;
            }
            if application_programs.len() == MAX_APPLICATION_OBJECTS {
                application_programs_truncated = true;
                break;
            }
            // IO_LIST starts at element 1, corresponding to object index 0.
            let index = page.query.start_index as usize - 1 + offset;
            application_programs.push(reader.application_program(index as u8).await);
        }
    }

    DeviceProperties {
        manufacturer_id,
        serial_number,
        firmware_revision,
        interface_objects,
        application_programs,
        application_programs_truncated,
    }
}

struct PropertyReader<'a, S> {
    tunnel: &'a mut ManagementTunnel<S>,
    source: u16,
    target: u16,
    expires: Instant,
}

impl<S: AsyncRead + AsyncWrite + Unpin> PropertyReader<'_, S> {
    async fn interface_objects(&mut self) -> InterfaceObjects {
        let count_query = PropertyQuery {
            start_index: 0,
            ..PropertyQuery::scalar(DEVICE_OBJECT, PID_IO_LIST, 2)
        };
        let reported_count = self.read(count_query, be_u16).await;
        let count = reported_count.value().copied().unwrap_or(0);
        let limit = count.min(MAX_INTERFACE_OBJECTS);
        let mut pages = Vec::new();
        for start in (1..=limit).step_by(IO_LIST_PAGE_SIZE.into()) {
            let page = self
                .read(
                    PropertyQuery {
                        start_index: start,
                        number_of_elements: (limit - start + 1).min(u16::from(IO_LIST_PAGE_SIZE))
                            as u8,
                        ..count_query
                    },
                    |bytes| {
                        let (elements, _) = bytes.as_chunks::<2>();
                        elements.iter().copied().map(u16::from_be_bytes).collect()
                    },
                )
                .await;
            let complete = page.value().is_some();
            pages.push(page);
            if !complete {
                break;
            }
        }
        InterfaceObjects {
            reported_count,
            pages,
            truncated: count > MAX_INTERFACE_OBJECTS,
        }
    }

    async fn application_program(&mut self, object_index: u8) -> ApplicationProgram {
        let version = self
            .read(
                PropertyQuery::scalar(object_index, PID_PROGRAM_VERSION, 5),
                |bytes| ApplicationVersion {
                    manufacturer_id: be_u16(&bytes[..2]),
                    program_number: be_u16(&bytes[2..4]),
                    version_byte: bytes[4],
                    major: bytes[4] >> 4,
                    minor: bytes[4] & 0x0f,
                },
            )
            .await;
        let load_state = self
            .read(
                PropertyQuery::scalar(object_index, PID_LOAD_STATE, 1),
                |bytes| {
                    let code = bytes[0];
                    let name = [
                        "unloaded",
                        "loaded",
                        "loading",
                        "error",
                        "unloading",
                        "load_completing",
                    ];
                    State {
                        code,
                        name: name.get(usize::from(code)).copied(),
                    }
                },
            )
            .await;
        let run_state = self
            .read(
                PropertyQuery::scalar(object_index, PID_RUN_STATE, 1),
                |bytes| {
                    let code = bytes[0];
                    let name = [
                        "halted",
                        "running",
                        "ready",
                        "terminated",
                        "starting",
                        "shutting_down",
                    ];
                    State {
                        code,
                        name: name.get(usize::from(code)).copied(),
                    }
                },
            )
            .await;
        ApplicationProgram {
            object_index,
            version,
            load_state,
            run_state,
        }
    }

    async fn read<T>(
        &mut self,
        query: PropertyQuery,
        decode: impl FnOnce(&[u8]) -> T,
    ) -> PropertyRead<T> {
        let outcome = self.read_outcome(query, decode).await;
        PropertyRead { query, outcome }
    }

    async fn read_outcome<T>(
        &mut self,
        query: PropertyQuery,
        decode: impl FnOnce(&[u8]) -> T,
    ) -> PropertyOutcome<T> {
        if Instant::now() >= self.expires {
            return PropertyOutcome::NotRead {
                detail: "Property inspection time budget exhausted.",
            };
        }
        let request = query.cemi(self.source, self.target);
        if let Err(error) = self.tunnel.send_cemi(&request).await {
            return PropertyOutcome::TransportError {
                detail: error.to_string(),
            };
        }
        let deadline = (Instant::now() + RESPONSE_TIMEOUT).min(self.expires);
        let receive = async {
            loop {
                let cemi = self.tunnel.receive_cemi().await?;
                if let Some(reply) = query.reply(&cemi, self.target, self.source) {
                    let raw_response_cemi_hex = hex(&cemi);
                    return std::io::Result::Ok(match reply {
                        PropertyReply::Data(data) => PropertyOutcome::Read {
                            value: decode(data),
                            raw_value_hex: hex(data),
                            raw_response_cemi_hex,
                        },
                        PropertyReply::Unavailable => PropertyOutcome::Unavailable {
                            raw_response_cemi_hex,
                        },
                        PropertyReply::Invalid(detail) => PropertyOutcome::InvalidResponse {
                            detail,
                            raw_response_cemi_hex,
                        },
                    });
                }
            }
        };
        match time::timeout_at(deadline, receive).await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(error)) => PropertyOutcome::TransportError {
                detail: error.to_string(),
            },
            Err(_) => PropertyOutcome::TimedOut,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum PropertyReply<'a> {
    Data(&'a [u8]),
    Unavailable,
    Invalid(&'static str),
}

impl PropertyQuery {
    const fn scalar(object_index: u8, property_id: u8, element_width: u8) -> Self {
        Self {
            object_index,
            property_id,
            start_index: 1,
            number_of_elements: 1,
            element_width,
        }
    }

    fn cemi(self, source: u16, target: u16) -> [u8; 15] {
        // A_PropertyValue_Read has an exact 10-bit APCI of 0x3d5.
        let [index_high, index_low] = self.start_index.to_be_bytes();
        let mut request = [0; 15];
        request[..9].copy_from_slice(&individual_request_header(source, target, 5));
        request[9..].copy_from_slice(&[
            0x03,
            0xd5,
            self.object_index,
            self.property_id,
            (self.number_of_elements << 4) | index_high,
            index_low,
        ]);
        request
    }

    fn reply(self, frame: &[u8], source: u16, destination: u16) -> Option<PropertyReply<'_>> {
        let (npdu_len, tpdu) = individual_indication(frame, source, destination)?;
        // Only unnumbered A_PropertyValue_Response (0x3d6) is expected.
        let [
            0x03,
            0xd6,
            object_index,
            property_id,
            elements_and_index,
            index_low,
            data @ ..,
        ] = tpdu
        else {
            return None;
        };
        let start_index = u16::from_be_bytes([elements_and_index & 0x0f, *index_low]);
        if *object_index != self.object_index
            || *property_id != self.property_id
            || start_index != self.start_index
        {
            return None;
        }
        if tpdu.len() != usize::from(npdu_len) + 1 {
            return Some(PropertyReply::Invalid(
                "The cEMI TPDU length does not match the response.",
            ));
        }
        let elements = elements_and_index >> 4;
        if elements == 0 && data.is_empty() {
            return Some(PropertyReply::Unavailable);
        }
        if elements != self.number_of_elements
            || data.len() != usize::from(elements) * usize::from(self.element_width)
        {
            return Some(PropertyReply::Invalid(
                "The property response has an unexpected element count or size.",
            ));
        }
        Some(PropertyReply::Data(data))
    }
}

fn be_u16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: u16 = 0x1109;
    const SLOT: u16 = 0x1104;
    const MANUFACTURER: PropertyQuery =
        PropertyQuery::scalar(DEVICE_OBJECT, PID_MANUFACTURER_ID, 2);

    #[test]
    fn matches_exact_source_destination_and_property_coordinates() {
        assert_eq!(
            MANUFACTURER.cemi(SLOT, TARGET),
            [
                0x11, 0, 0xbc, 0x60, 0x11, 4, 0x11, 9, 5, 3, 0xd5, 0, 12, 0x10, 1
            ]
        );
        let mut frame = [
            0x29, 0, 0xbc, 0x60, 0x11, 9, 0x11, 4, 7, 3, 0xd6, 0, 12, 0x10, 1, 0, 0x83,
        ];
        assert_eq!(
            MANUFACTURER.reply(&frame, TARGET, SLOT),
            Some(PropertyReply::Data(&[0, 0x83]))
        );
        assert_eq!(MANUFACTURER.reply(&frame, TARGET + 1, SLOT), None);
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT + 1), None);
        frame[14] += 1;
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT), None);
        frame[14] -= 1;
        frame[11] += 1;
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT), None);
        frame[11] -= 1;
        frame[12] += 1;
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT), None);
        frame[12] -= 1;
        frame[9] = 0x43;
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT), None);
        frame[9] = 3;
        frame[3] = 0xe0;
        assert_eq!(MANUFACTURER.reply(&frame, TARGET, SLOT), None);
    }

    #[test]
    fn distinguishes_negative_response_from_malformed_payloads() {
        let declined = [
            0x29, 0, 0xbc, 0x60, 0x11, 9, 0x11, 4, 5, 3, 0xd6, 0, 12, 0, 1,
        ];
        assert_eq!(
            MANUFACTURER.reply(&declined, TARGET, SLOT),
            Some(PropertyReply::Unavailable)
        );
        let short = [
            0x29, 0, 0xbc, 0x60, 0x11, 9, 0x11, 4, 6, 3, 0xd6, 0, 12, 0x10, 1, 0,
        ];
        assert!(matches!(
            MANUFACTURER.reply(&short, TARGET, SLOT),
            Some(PropertyReply::Invalid(_))
        ));
        let bad_length = [
            0x29, 0, 0xbc, 0x60, 0x11, 9, 0x11, 4, 7, 3, 0xd6, 0, 12, 0x10, 1, 0,
        ];
        assert!(matches!(
            MANUFACTURER.reply(&bad_length, TARGET, SLOT),
            Some(PropertyReply::Invalid(_))
        ));
    }
}
