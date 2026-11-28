//! Offline table images for a scoped System 7 download to the MDT BE-TA55P8.02.
//!
//! Scope is application M-0083_A-0224-20-FC8F and its switch, toggle feedback,
//! and external LED objects at ASAP 60, 61, and 98. Their descriptors and
//! addresses come from the product data. The live descriptors must already
//! describe these roles under the installed parameters.
//!
//! Bussard 0.12.0 documents the 0705 captures and partial-download geometry:
//! https://github.com/tmbo/bussard/blob/0.12.0/crates/bussard-download/src/apply_sys7.rs
//! https://github.com/tmbo/bussard/blob/0.12.0/crates/bussard-download/src/compute_sys7.rs

use std::{collections::BTreeSet, fmt};

use serde::Serialize;

use crate::system7_tables::{self, DecodedTables, NewLink};

pub(crate) const GROUP_ADDRESS_ENTRIES_START: u16 = system7_tables::ADDRESS_TABLE_START + 3;
pub(crate) const GROUP_OBJECT_TABLE_START: u16 = 0x4400;
pub(crate) const GROUP_OBJECT_TABLE_SIZE: usize = 464;
const OBJECT_COUNT: usize = 115;
const HEADER_SIZE: usize = 3;
const DESCRIPTOR_SIZE: usize = 4;
pub(crate) const GROUP_OBJECT_ACTIVE_SIZE: usize = HEADER_SIZE + OBJECT_COUNT * DESCRIPTOR_SIZE;

const RAM_FLAGS_POINTER: [u8; 2] = 0x0700u16.to_be_bytes();
const ONE_BIT_TYPE: u8 = 0x00;
const CONFIG_COMMUNICATION: u8 = 0x04;
const CONFIG_READ: u8 = 0x08;
const CONFIG_WRITE: u8 = 0x10;
const CONFIG_TRANSMIT: u8 = 0x40;
const CONFIG_UPDATE: u8 = 0x80;
const ROLE_FLAGS: u8 = CONFIG_READ | CONFIG_WRITE | CONFIG_TRANSMIT | CONFIG_UPDATE;

pub(crate) struct Baseline<'a> {
    pub(crate) address_table: &'a [u8],
    pub(crate) association_table: &'a [u8],
    pub(crate) group_object_table: &'a [u8],
}

/// Active ranges only. The address table's individual address at +1..+3
/// and the bytes outside these ranges are intentionally outside the images.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DownloadImages {
    pub(crate) address_count: [u8; 1],
    pub(crate) address_entries: Vec<u8>,
    pub(crate) association_table: Vec<u8>,
    pub(crate) group_object_table: Vec<u8>,
    pub(crate) flag_changes: Vec<FlagChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FlagChange {
    pub(crate) asap: u8,
    pub(crate) address: u16,
    pub(crate) before: u8,
    pub(crate) after: u8,
}

#[derive(Debug)]
pub(crate) enum ImageError {
    Tables(system7_tables::TableError),
    Scope(String),
}

impl fmt::Display for ImageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tables(error) => error.fmt(formatter),
            Self::Scope(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ImageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tables(error) => Some(error),
            Self::Scope(_) => None,
        }
    }
}

impl From<system7_tables::TableError> for ImageError {
    fn from(error: system7_tables::TableError) -> Self {
        Self::Tables(error)
    }
}

struct ObjectRole {
    asap: u8,
    data_pointer: u16,
    flags: u8,
}

const SWITCH: ObjectRole = ObjectRole {
    asap: 60,
    data_pointer: 0x078c,
    flags: CONFIG_TRANSMIT,
};
const TOGGLE_FEEDBACK: ObjectRole = ObjectRole {
    asap: 61,
    data_pointer: 0x07ac,
    flags: CONFIG_TRANSMIT | CONFIG_WRITE | CONFIG_UPDATE,
};
const EXTERNAL_LED: ObjectRole = ObjectRole {
    asap: 98,
    data_pointer: 0x08ae,
    flags: CONFIG_TRANSMIT | CONFIG_WRITE | CONFIG_UPDATE,
};
const ROLES: [ObjectRole; 3] = [SWITCH, TOGGLE_FEEDBACK, EXTERNAL_LED];

/// Builds the three active table images over one authenticated device baseline.
/// The caller verifies the device, application identity, and load states.
pub(crate) fn prepare(
    baseline: &Baseline<'_>,
    expected_ia: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
) -> Result<DownloadImages, ImageError> {
    let observed = system7_tables::decode(baseline.address_table, baseline.association_table)?;
    let plan = system7_tables::plan_new_links(&observed, expected_ia, links, unavailable_groups)?;
    validate_links(links)?;

    let mut group_object_table = group_object_image(baseline.group_object_table, &observed)?;
    let flag_changes = apply_communication_flags(&mut group_object_table)?;
    let desired = plan.projected_tables;
    let address_count = [u8::try_from(desired.group_addresses.len() + 1)
        .map_err(|_| ImageError::Scope("address table count exceeds one octet".into()))?];
    let address_entries: Vec<u8> = desired
        .group_addresses
        .iter()
        .flat_map(|address| address.to_be_bytes())
        .collect();
    let association_count = u8::try_from(desired.associations.len())
        .map_err(|_| ImageError::Scope("association table count exceeds one octet".into()))?;
    let association_table: Vec<u8> = std::iter::once(association_count)
        .chain(
            desired
                .associations
                .iter()
                .flat_map(|row| [row.tsap, row.asap]),
        )
        .collect();

    Ok(DownloadImages {
        address_count,
        address_entries,
        association_table,
        group_object_table,
        flag_changes,
    })
}

fn validate_links(links: &[NewLink]) -> Result<(), ImageError> {
    let lookup = |asap| {
        links
            .iter()
            .find(|link| link.asap == asap)
            .map(|link| link.group_address)
    };
    let scope_error = || {
        ImageError::Scope(
            "expected one switch link and two feedback links for ASAPs 60, 61, and 98".into(),
        )
    };
    if links.len() != ROLES.len() {
        return Err(scope_error());
    }
    let command = lookup(SWITCH.asap).ok_or_else(scope_error)?;
    let status = lookup(TOGGLE_FEEDBACK.asap).ok_or_else(scope_error)?;
    let led = lookup(EXTERNAL_LED.asap).ok_or_else(scope_error)?;
    if command == status || status != led {
        return Err(ImageError::Scope(
            "the switch needs a distinct group from the shared toggle feedback and LED group"
                .into(),
        ));
    }
    Ok(())
}

fn group_object_image(bytes: &[u8], observed: &DecodedTables) -> Result<Vec<u8>, ImageError> {
    if !(GROUP_OBJECT_ACTIVE_SIZE..=GROUP_OBJECT_TABLE_SIZE).contains(&bytes.len()) {
        return Err(ImageError::Scope(format!(
            "expected {GROUP_OBJECT_ACTIVE_SIZE} active group object bytes in a {GROUP_OBJECT_TABLE_SIZE}-byte segment, got {}",
            bytes.len()
        )));
    }
    if usize::from(bytes[0]) != OBJECT_COUNT || bytes[1..HEADER_SIZE] != RAM_FLAGS_POINTER {
        return Err(ImageError::Scope(format!(
            "unexpected group object header {:02x} {:02x} {:02x}",
            bytes[0], bytes[1], bytes[2]
        )));
    }
    if let Some(row) = observed
        .associations
        .iter()
        .find(|row| usize::from(row.asap) >= OBJECT_COUNT)
    {
        return Err(ImageError::Scope(format!(
            "observed ASAP {} has no group object descriptor",
            row.asap
        )));
    }
    Ok(bytes[..GROUP_OBJECT_ACTIVE_SIZE].to_vec())
}

fn apply_communication_flags(image: &mut [u8]) -> Result<Vec<FlagChange>, ImageError> {
    let mut changes = Vec::new();
    for role in ROLES {
        let offset = HEADER_SIZE + DESCRIPTOR_SIZE * usize::from(role.asap);
        let pointer = u16::from_be_bytes([image[offset], image[offset + 1]]);
        let config = image[offset + 2];
        let type_code = image[offset + 3];
        if pointer != role.data_pointer
            || type_code != ONE_BIT_TYPE
            || config & ROLE_FLAGS != role.flags
        {
            return Err(ImageError::Scope(format!(
                "ASAP {} descriptor does not match its configured 1-bit role (pointer 0x{pointer:04x}, CONFIG 0x{config:02x}, TYPE 0x{type_code:02x})",
                role.asap
            )));
        }
        let updated = config | CONFIG_COMMUNICATION;
        if updated != config {
            image[offset + 2] = updated;
            changes.push(FlagChange {
                asap: role.asap,
                address: GROUP_OBJECT_TABLE_START + (offset + 2) as u16,
                before: config,
                after: updated,
            });
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: [u8; 7] = [2, 0x12, 0x34, 0x02, 0x01, 0xa5, 0xa6];
    const ASSOCIATION: [u8; 5] = [1, 1, 34, 0xb5, 0xb6];
    const DESIRED: [NewLink; 3] = [
        NewLink {
            asap: 98,
            group_address: 0x0300,
        },
        NewLink {
            asap: 60,
            group_address: 0x0100,
        },
        NewLink {
            asap: 61,
            group_address: 0x0300,
        },
    ];

    fn object_image() -> [u8; GROUP_OBJECT_TABLE_SIZE] {
        let mut data = [0xa9; GROUP_OBJECT_TABLE_SIZE];
        data[..HEADER_SIZE].copy_from_slice(&[0x73, 0x07, 0x00]);
        for (role, config) in ROLES.iter().zip([0x43, 0xd1, 0xd2]) {
            let offset = HEADER_SIZE + DESCRIPTOR_SIZE * usize::from(role.asap);
            let [msb, lsb] = role.data_pointer.to_be_bytes();
            data[offset..offset + 4].copy_from_slice(&[msb, lsb, config, 0x00]);
        }
        data
    }

    fn baseline(group_object_table: &[u8]) -> Baseline<'_> {
        Baseline {
            address_table: &ADDRESS,
            association_table: &ASSOCIATION,
            group_object_table,
        }
    }

    #[test]
    fn encodes_active_ranges_and_preserves_every_other_group_object_byte() {
        let original = object_image();
        let images = prepare(&baseline(&original), 0x1234, &DESIRED, &BTreeSet::new()).unwrap();
        assert_eq!(images.address_count, [4]);
        assert_eq!(images.address_entries, [0x01, 0x00, 0x02, 0x01, 0x03, 0x00]);
        assert_eq!(images.association_table, [4, 2, 34, 1, 60, 3, 61, 3, 98]);
        assert_eq!(GROUP_ADDRESS_ENTRIES_START, 0x4003);
        assert_eq!(images.group_object_table.len(), GROUP_OBJECT_ACTIVE_SIZE);
        assert_eq!(
            images.flag_changes,
            [
                FlagChange {
                    asap: 60,
                    address: 0x44f5,
                    before: 0x43,
                    after: 0x47
                },
                FlagChange {
                    asap: 61,
                    address: 0x44f9,
                    before: 0xd1,
                    after: 0xd5
                },
                FlagChange {
                    asap: 98,
                    address: 0x458d,
                    before: 0xd2,
                    after: 0xd6
                },
            ]
        );
        let mut after = original;
        after[..GROUP_OBJECT_ACTIVE_SIZE].copy_from_slice(&images.group_object_table);
        let changes: Vec<_> = original
            .iter()
            .zip(after)
            .enumerate()
            .filter_map(|(offset, (&before, after))| {
                (before != after).then_some((offset, before ^ after))
            })
            .collect();
        assert_eq!(changes, [(0xf5, 4), (0xf9, 4), (0x18d, 4)]);
        assert_eq!(after.last(), original.last());
    }

    #[test]
    fn leaves_already_active_communication_bits_untouched() {
        let mut original = object_image();
        original[0xf5] |= CONFIG_COMMUNICATION;
        let images = prepare(
            &baseline(&original[..GROUP_OBJECT_ACTIVE_SIZE]),
            0x1234,
            &DESIRED,
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(images.group_object_table[0xf5], original[0xf5]);
        assert_eq!(
            images
                .flag_changes
                .iter()
                .map(|change| change.asap)
                .collect::<Vec<_>>(),
            [61, 98]
        );
    }

    #[test]
    fn refuses_wrong_geometry_and_object_role() {
        let original = object_image();
        for length in [GROUP_OBJECT_ACTIVE_SIZE - 1, GROUP_OBJECT_TABLE_SIZE + 1] {
            let wrong_size = vec![0; length];
            assert!(prepare(&baseline(&wrong_size), 0x1234, &DESIRED, &BTreeSet::new()).is_err());
        }
        for (offset, change) in [
            (0, 0x01),
            (2, 0x01),
            (0xf3, 0x01),
            (0xf5, CONFIG_WRITE),
            (0xf6, 0x03),
            (0xf9, CONFIG_UPDATE),
            (0x18d, CONFIG_WRITE),
        ] {
            let mut wrong = original;
            wrong[offset] ^= change;
            assert!(prepare(&baseline(&wrong), 0x1234, &DESIRED, &BTreeSet::new()).is_err());
        }
    }

    #[test]
    fn refuses_changed_link_scope_address_collision_and_missing_descriptors() {
        let original = object_image();
        for alternative in [
            NewLink {
                asap: 99,
                ..DESIRED[0]
            },
            NewLink {
                group_address: 0x0100,
                ..DESIRED[0]
            },
            NewLink {
                group_address: 0x0201,
                ..DESIRED[0]
            },
        ] {
            let links = [alternative, DESIRED[1], DESIRED[2]];
            assert!(prepare(&baseline(&original), 0x1234, &links, &BTreeSet::new()).is_err());
        }
        let missing_descriptor = Baseline {
            association_table: &[1, 1, OBJECT_COUNT as u8],
            ..baseline(&original)
        };
        assert!(prepare(&missing_descriptor, 0x1234, &DESIRED, &BTreeSet::new()).is_err());
        let reserved = BTreeSet::from([0x0300]);
        assert!(prepare(&baseline(&original), 0x1234, &DESIRED, &reserved).is_err());
        assert!(prepare(&baseline(&original), 0x1235, &DESIRED, &BTreeSet::new()).is_err());
    }
}
