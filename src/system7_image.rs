//! Offline table images for scoped downloads to supported MDT System 7 keypads.
//!
//! The manufacturer's module definitions supply the object descriptors and
//! the offsets of the live single-button toggle parameters for each profile.
//!
//! Bussard 0.12.0 documents the 0705 captures and partial-download geometry:
//! https://github.com/tmbo/bussard/blob/0.12.0/crates/bussard-download/src/apply_sys7.rs
//! https://github.com/tmbo/bussard/blob/0.12.0/crates/bussard-download/src/compute_sys7.rs

use std::{collections::BTreeSet, fmt};

use serde::Serialize;

use crate::system7_tables::{self, DecodedTables, NewLink};

pub(crate) const GROUP_ADDRESS_ENTRIES_START: u16 = system7_tables::ADDRESS_TABLE_START + 3;
pub(crate) const GROUP_OBJECT_TABLE_START: u16 = 0x4400;
const HEADER_SIZE: usize = 3;
const DESCRIPTOR_SIZE: usize = 4;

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
    pub(crate) parameters: &'a [u8],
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

#[derive(Clone, Copy, Debug)]
struct ObjectRole {
    asap: u8,
    data_pointer: u16,
    flags: u8,
}

#[derive(Debug)]
struct KeyProfile {
    number: u8,
    parameter_base: usize,
    command: ObjectRole,
    feedback: Option<ObjectRole>,
    feedback_required: bool,
    led: Option<ObjectRole>,
}

#[derive(Debug)]
pub(crate) struct Profile {
    pub(crate) application_id: &'static str,
    pub(crate) application: [u8; 5],
    pub(crate) hardware: [u8; 6],
    pub(crate) parameter_start: u16,
    pub(crate) parameter_size: usize,
    object_count: usize,
    keys: &'static [KeyProfile],
}

impl Profile {
    pub(crate) const fn group_object_size(&self) -> usize {
        self.active_group_object_size() + 1
    }

    const fn active_group_object_size(&self) -> usize {
        HEADER_SIZE + self.object_count * DESCRIPTOR_SIZE
    }
}

const fn switch(asap: u8, data_pointer: u16) -> ObjectRole {
    ObjectRole {
        asap,
        data_pointer,
        flags: CONFIG_TRANSMIT,
    }
}

const fn feedback(asap: u8, data_pointer: u16) -> ObjectRole {
    ObjectRole {
        asap,
        data_pointer,
        flags: CONFIG_TRANSMIT | CONFIG_WRITE | CONFIG_UPDATE,
    }
}

const LOWER_KEYS: [KeyProfile; 4] = [
    KeyProfile {
        number: 5,
        parameter_base: 202,
        command: switch(40, 0x0784),
        feedback: Some(feedback(41, 0x07a4)),
        feedback_required: false,
        led: None,
    },
    KeyProfile {
        number: 6,
        parameter_base: 250,
        command: switch(50, 0x0788),
        feedback: Some(feedback(51, 0x07a8)),
        feedback_required: true,
        led: None,
    },
    KeyProfile {
        number: 7,
        parameter_base: 298,
        command: switch(60, 0x078c),
        feedback: Some(feedback(61, 0x07ac)),
        feedback_required: true,
        led: Some(feedback(98, 0x08ae)),
    },
    KeyProfile {
        number: 8,
        parameter_base: 346,
        command: switch(70, 0x0790),
        feedback: Some(feedback(71, 0x07b0)),
        feedback_required: true,
        led: None,
    },
];
pub(crate) const EIGHT_FOLD: Profile = Profile {
    application_id: system7_tables::APPLICATION_ID,
    application: [0x00, 0x83, 0x02, 0x24, 0x20],
    hardware: [0x00, 0x00, 0x00, 0x00, 0x02, 0x36],
    parameter_start: 0x45d0,
    parameter_size: 586,
    object_count: 115,
    keys: &LOWER_KEYS,
};
pub(crate) const FOUR_FOLD: Profile = Profile {
    application_id: "M-0083_A-0226-20-90A5",
    application: [0x00, 0x83, 0x02, 0x26, 0x20],
    hardware: [0x00, 0x00, 0x00, 0x00, 0x02, 0x38],
    parameter_start: 0x4510,
    parameter_size: 334,
    object_count: 67,
    keys: &[KeyProfile {
        number: 3,
        parameter_base: 106,
        command: switch(20, 0x074c),
        feedback: None,
        feedback_required: false,
        led: None,
    }],
};
const SWITCH_TOGGLE_PARAMETERS: [(usize, u8); 4] = [(1, 0), (3, 29), (20, 2), (33, 0)];

/// Builds the three active table images over one authenticated device baseline.
/// The caller verifies the device, application identity, and load states.
pub(crate) fn prepare(
    profile: &Profile,
    baseline: &Baseline<'_>,
    expected_ia: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
) -> Result<DownloadImages, ImageError> {
    let observed = system7_tables::decode(baseline.address_table, baseline.association_table)?;
    let plan = system7_tables::plan_new_links(&observed, expected_ia, links, unavailable_groups)?;
    if baseline.parameters.len() != profile.parameter_size {
        return Err(ImageError::Scope(format!(
            "expected {} parameter bytes for {}, got {}",
            profile.parameter_size,
            profile.application_id,
            baseline.parameters.len()
        )));
    }
    let roles = validate_links(profile, links, baseline.parameters)?;

    let mut group_object_table =
        group_object_image(profile, baseline.group_object_table, &observed)?;
    let flag_changes = apply_communication_flags(&mut group_object_table, &roles)?;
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

fn validate_links(
    profile: &Profile,
    links: &[NewLink],
    parameters: &[u8],
) -> Result<Vec<ObjectRole>, ImageError> {
    let lookup = |asap| {
        links
            .iter()
            .find(|link| link.asap == asap)
            .map(|link| link.group_address)
    };
    let mut roles = Vec::new();
    let mut groups = BTreeSet::new();
    for key in profile.keys {
        let command = lookup(key.command.asap);
        let status = key
            .feedback
            .and_then(|role| lookup(role.asap).map(|group| (role, group)));
        let led = key
            .led
            .and_then(|role| lookup(role.asap).map(|group| (role, group)));
        if command.is_none() && status.is_none() && led.is_none() {
            continue;
        }
        let command = command.ok_or_else(|| {
            ImageError::Scope(format!("Button {} requires a switch link", key.number))
        })?;
        if (key.feedback_required && status.is_none())
            || led.is_some_and(|(_, group)| Some(group) != status.map(|(_, group)| group))
        {
            return Err(ImageError::Scope(format!(
                "Button {} requires a feedback link. Its LED, if linked, must share that group",
                key.number
            )));
        }
        if !groups.insert(command) || status.is_some_and(|(_, group)| !groups.insert(group)) {
            return Err(ImageError::Scope(
                "Each button command and feedback require distinct group addresses".into(),
            ));
        }
        // The static button-pair selector has no storage of its own. In the
        // downloaded application the module's main type, send value type and
        // subtype distinguish independent switch toggles from paired rockers.
        for (offset, expected) in SWITCH_TOGGLE_PARAMETERS {
            let actual = parameters.get(key.parameter_base + offset).copied();
            if actual != Some(expected) {
                return Err(ImageError::Scope(format!(
                    "Button {} is not configured as an independent one-bit toggle in the live application. Module offset {offset} returned {actual:02x?}, expected {expected:02x}",
                    key.number
                )));
            }
        }
        roles.push(key.command);
        if let Some((role, _)) = status {
            roles.push(role);
        }
        if let Some((role, _)) = led {
            roles.push(role);
        }
    }
    if roles.len() != links.len() {
        return Err(ImageError::Scope(
            "Requested links include an unsupported button object".into(),
        ));
    }
    Ok(roles)
}

fn group_object_image(
    profile: &Profile,
    bytes: &[u8],
    observed: &DecodedTables,
) -> Result<Vec<u8>, ImageError> {
    let active_size = profile.active_group_object_size();
    let segment_size = profile.group_object_size();
    if !(active_size..=segment_size).contains(&bytes.len()) {
        return Err(ImageError::Scope(format!(
            "expected {active_size} active group object bytes in a {segment_size}-byte segment, got {}",
            bytes.len()
        )));
    }
    if usize::from(bytes[0]) != profile.object_count || bytes[1..HEADER_SIZE] != RAM_FLAGS_POINTER {
        return Err(ImageError::Scope(format!(
            "unexpected group object header {:02x} {:02x} {:02x}",
            bytes[0], bytes[1], bytes[2]
        )));
    }
    if let Some(row) = observed
        .associations
        .iter()
        .find(|row| usize::from(row.asap) >= profile.object_count)
    {
        return Err(ImageError::Scope(format!(
            "observed ASAP {} has no group object descriptor",
            row.asap
        )));
    }
    Ok(bytes[..active_size].to_vec())
}

fn apply_communication_flags(
    image: &mut [u8],
    roles: &[ObjectRole],
) -> Result<Vec<FlagChange>, ImageError> {
    let mut changes = Vec::new();
    for role in roles {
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

    const GROUP_OBJECT_TABLE_SIZE: usize = 464;
    const GROUP_OBJECT_ACTIVE_SIZE: usize = 463;
    const ADDRESS: [u8; 7] = [2, 0x12, 0x34, 0x02, 0x01, 0xa5, 0xa6];
    const ASSOCIATION: [u8; 5] = [1, 1, 34, 0xb5, 0xb6];
    const PARAMETERS: [u8; 586] = {
        let mut bytes = [0; 586];
        let mut i = 0;
        while i < 4 {
            let offset = 202 + i * 48;
            bytes[offset + 3] = 29;
            bytes[offset + 20] = 2;
            i += 1;
        }
        bytes
    };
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
        let roles = LOWER_KEYS
            .iter()
            .flat_map(|key| [Some(key.command), key.feedback, key.led])
            .flatten();
        for role in roles {
            let offset = HEADER_SIZE + DESCRIPTOR_SIZE * usize::from(role.asap);
            let [msb, lsb] = role.data_pointer.to_be_bytes();
            let config = match role.asap {
                61 => 0xd1,
                98 => 0xd2,
                _ => role.flags | 3,
            };
            data[offset..offset + 4].copy_from_slice(&[msb, lsb, config, 0x00]);
        }
        data
    }

    fn baseline(group_object_table: &[u8]) -> Baseline<'_> {
        Baseline {
            address_table: &ADDRESS,
            association_table: &ASSOCIATION,
            group_object_table,
            parameters: &PARAMETERS,
        }
    }

    #[test]
    fn adds_separate_switches_and_a_scene_without_changing_the_existing_lamp() {
        let mut original = object_image();
        original[0xf5] |= CONFIG_COMMUNICATION;
        let links = [
            NewLink {
                asap: 40,
                group_address: 0x0305,
            },
            NewLink {
                asap: 50,
                group_address: 0x0303,
            },
            NewLink {
                asap: 51,
                group_address: 0x0304,
            },
            NewLink {
                asap: 70,
                group_address: 0x0301,
            },
            NewLink {
                asap: 71,
                group_address: 0x0302,
            },
        ];
        let images = prepare(
            &EIGHT_FOLD,
            &baseline(&original),
            0x1234,
            &links,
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
            [40, 50, 51, 70, 71]
        );

        let mut shared = PARAMETERS;
        shared[250 + 3] = 26;
        let paired = Baseline {
            parameters: &shared,
            ..baseline(&original)
        };
        assert!(
            prepare(&EIGHT_FOLD, &paired, 0x1234, &links, &BTreeSet::new())
                .unwrap_err()
                .to_string()
                .contains("Button 6")
        );
    }

    #[test]
    fn encodes_active_ranges_and_preserves_every_other_group_object_byte() {
        let original = object_image();
        let images = prepare(
            &EIGHT_FOLD,
            &baseline(&original),
            0x1234,
            &DESIRED,
            &BTreeSet::new(),
        )
        .unwrap();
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
            &EIGHT_FOLD,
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
            assert!(
                prepare(
                    &EIGHT_FOLD,
                    &baseline(&wrong_size),
                    0x1234,
                    &DESIRED,
                    &BTreeSet::new()
                )
                .is_err()
            );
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
            assert!(
                prepare(
                    &EIGHT_FOLD,
                    &baseline(&wrong),
                    0x1234,
                    &DESIRED,
                    &BTreeSet::new()
                )
                .is_err()
            );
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
            assert!(
                prepare(
                    &EIGHT_FOLD,
                    &baseline(&original),
                    0x1234,
                    &links,
                    &BTreeSet::new()
                )
                .is_err()
            );
        }
        let missing_descriptor = Baseline {
            association_table: &[1, 1, 115],
            ..baseline(&original)
        };
        assert!(
            prepare(
                &EIGHT_FOLD,
                &missing_descriptor,
                0x1234,
                &DESIRED,
                &BTreeSet::new()
            )
            .is_err()
        );
        let reserved = BTreeSet::from([0x0300]);
        assert!(
            prepare(
                &EIGHT_FOLD,
                &baseline(&original),
                0x1234,
                &DESIRED,
                &reserved
            )
            .is_err()
        );
        assert!(
            prepare(
                &EIGHT_FOLD,
                &baseline(&original),
                0x1235,
                &DESIRED,
                &BTreeSet::new()
            )
            .is_err()
        );
    }

    const FOUR_FOLD_COMMAND: NewLink = NewLink {
        asap: 20,
        group_address: 0x0100,
    };
    const FOUR_FOLD_PARAMETERS: [u8; 334] = {
        let mut parameters = [0; 334];
        parameters[109] = 29;
        parameters[126] = 2;
        parameters
    };

    fn four_fold_objects() -> [u8; 272] {
        let mut objects = [0xa5; 272];
        objects[..3].copy_from_slice(&[0x43, 0x07, 0x00]);
        objects[83..87].copy_from_slice(&[0x07, 0x4c, 0x43, 0x00]);
        objects[87..91].copy_from_slice(&[0x07, 0x5c, 0xd3, 0x00]);
        objects[219..223].copy_from_slice(&[0x07, 0xe6, 0xd3, 0x00]);
        objects
    }

    #[test]
    fn four_fold_button_three_links_only_the_command_and_respects_its_segment() {
        let objects = four_fold_objects();
        let before = Baseline {
            group_object_table: &objects,
            parameters: &FOUR_FOLD_PARAMETERS,
            ..baseline(&objects)
        };
        let images = prepare(
            &FOUR_FOLD,
            &before,
            0x1234,
            &[FOUR_FOLD_COMMAND],
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(images.address_count, [3]);
        assert_eq!(images.address_entries, [0x01, 0x00, 0x02, 0x01]);
        assert_eq!(images.association_table, [2, 1, 20, 2, 34]);
        assert_eq!(images.group_object_table.len(), 271);
        assert_eq!(
            images.flag_changes,
            [FlagChange {
                asap: 20,
                address: 0x4455,
                before: 0x43,
                after: 0x47,
            }]
        );
        let mut expected = objects;
        expected[85] = 0x47;
        assert_eq!(images.group_object_table, expected[..271]);
        assert_eq!(FOUR_FOLD.parameter_start, 0x4510);
    }

    #[test]
    fn four_fold_refuses_feedback_led_and_mismatched_live_mode_or_descriptor() {
        let objects = four_fold_objects();
        let before = Baseline {
            group_object_table: &objects,
            parameters: &FOUR_FOLD_PARAMETERS,
            ..baseline(&objects)
        };
        let prepare_four_fold = |before: &Baseline<'_>, links: &[NewLink]| {
            prepare(&FOUR_FOLD, before, 0x1234, links, &BTreeSet::new())
        };
        for asap in [21, 54] {
            let extra = NewLink {
                asap,
                group_address: 0x0300,
            };
            assert!(prepare_four_fold(&before, &[FOUR_FOLD_COMMAND, extra]).is_err());
        }
        for offset in [107, 109, 126, 139] {
            let mut parameters = FOUR_FOLD_PARAMETERS;
            parameters[offset] ^= 1;
            let changed = Baseline {
                parameters: &parameters,
                ..before
            };
            assert!(prepare_four_fold(&changed, &[FOUR_FOLD_COMMAND]).is_err());
        }
        let mut wrong_descriptor = objects;
        wrong_descriptor[84] ^= 1;
        let changed = Baseline {
            group_object_table: &wrong_descriptor,
            ..before
        };
        assert!(prepare_four_fold(&changed, &[FOUR_FOLD_COMMAND]).is_err());
        let already_linked = Baseline {
            association_table: &[1, 1, 20],
            ..before
        };
        assert!(prepare_four_fold(&already_linked, &[FOUR_FOLD_COMMAND]).is_err());
    }
}
