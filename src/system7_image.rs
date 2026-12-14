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

use crate::system7_tables::{self, DecodedTables, NewLink, Replacement};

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
const LED_FUNCTION_MASK: u8 = 0x0f;
const LED_EXTERNAL_OBJECT: u8 = 0x01;
const LED_INACTIVE: u8 = 0x00;
const LED_INTERNAL_OBJECT: u8 = 0x02;
const LED_BUTTON_ACTIVATION: u8 = 0x04;

pub(crate) struct Baseline<'a> {
    pub(crate) address_table: &'a [u8],
    pub(crate) association_table: &'a [u8],
    pub(crate) group_object_table: &'a [u8],
    pub(crate) parameters: &'a [u8],
}

/// Active table ranges and individually permitted parameter byte changes.
/// Address-table writes skip the individual address at +1..+3.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DownloadImages {
    pub(crate) address_count: [u8; 1],
    pub(crate) address_entries: Vec<u8>,
    pub(crate) association_table: Vec<u8>,
    pub(crate) group_object_table: Vec<u8>,
    pub(crate) flag_changes: Vec<FlagChange>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) parameter_changes: Vec<ParameterChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) replacement: Option<Replacement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FlagChange {
    pub(crate) asap: u8,
    pub(crate) address: u16,
    pub(crate) before: u8,
    pub(crate) after: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ParameterChange {
    pub(crate) asap: u8,
    pub(crate) address: u16,
    pub(crate) before: u8,
    pub(crate) after: u8,
}

#[derive(Debug, Serialize)]
pub(crate) struct StatusLedDiagnostics {
    application: &'static str,
    individual_address: u16,
    led_lock: ParameterRead,
    led_lock_object: ObjectRead,
    orientation_mode: ParameterRead,
    orientation_object: ObjectRead,
    power_return: ParameterRead,
    request_led_status_on_power_return: bool,
    leds: Vec<LedRead>,
}

#[derive(Clone, Copy, Debug, Serialize)]
struct ParameterRead {
    address: u16,
    value: u8,
}

#[derive(Debug, Serialize)]
struct ObjectRead {
    asap: u8,
    group_addresses: Vec<u16>,
    communication_enabled: bool,
    descriptor: [u8; DESCRIPTOR_SIZE],
}

#[derive(Debug, Serialize)]
struct LedRead {
    button: u8,
    #[serde(flatten)]
    object: ObjectRead,
    raw_block: [u8; 10],
    mode: ParameterRead,
    function: &'static str,
    on_color: ParameterRead,
    on_color_name: &'static str,
    off_color: ParameterRead,
    off_color_name: &'static str,
    blinking: ParameterRead,
    priority: ParameterRead,
    cyclic_read: ParameterRead,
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
    led: Option<LedRole>,
}

#[derive(Clone, Copy, Debug)]
struct LedRole {
    object: ObjectRole,
    parameter_base: usize,
}

struct LinkScope {
    changed_roles: Vec<ObjectRole>,
    reused_links: Vec<NewLink>,
    parameter_changes: Vec<ParameterChange>,
}

#[derive(Debug)]
pub(crate) struct Profile {
    pub(crate) application_id: &'static str,
    pub(crate) application: [u8; 5],
    pub(crate) hardware: [u8; 6],
    pub(crate) parameter_start: u16,
    pub(crate) parameter_size: usize,
    led_lock_offset: usize,
    led_lock_asap: u8,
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

const fn external_led(asap: u8, data_pointer: u16, parameter_base: usize) -> LedRole {
    LedRole {
        object: feedback(asap, data_pointer),
        parameter_base,
    }
}

const EIGHT_FOLD_KEYS: [KeyProfile; 6] = [
    KeyProfile {
        number: 3,
        parameter_base: 106,
        command: switch(20, 0x077c),
        feedback: Some(feedback(21, 0x079c)),
        feedback_required: false,
        led: Some(external_led(94, 0x08aa, 422)),
    },
    KeyProfile {
        number: 4,
        parameter_base: 154,
        command: switch(30, 0x0780),
        feedback: None,
        feedback_required: false,
        led: Some(external_led(95, 0x08ab, 432)),
    },
    KeyProfile {
        number: 5,
        parameter_base: 202,
        command: switch(40, 0x0784),
        feedback: Some(feedback(41, 0x07a4)),
        feedback_required: false,
        led: Some(external_led(96, 0x08ac, 442)),
    },
    KeyProfile {
        number: 6,
        parameter_base: 250,
        command: switch(50, 0x0788),
        feedback: Some(feedback(51, 0x07a8)),
        feedback_required: true,
        led: Some(external_led(97, 0x08ad, 452)),
    },
    KeyProfile {
        number: 7,
        parameter_base: 298,
        command: switch(60, 0x078c),
        feedback: Some(feedback(61, 0x07ac)),
        feedback_required: true,
        led: Some(external_led(98, 0x08ae, 462)),
    },
    KeyProfile {
        number: 8,
        parameter_base: 346,
        command: switch(70, 0x0790),
        feedback: Some(feedback(71, 0x07b0)),
        feedback_required: true,
        led: Some(external_led(99, 0x08af, 472)),
    },
];
pub(crate) const EIGHT_FOLD: Profile = Profile {
    application_id: system7_tables::APPLICATION_ID,
    application: [0x00, 0x83, 0x02, 0x24, 0x20],
    hardware: [0x00, 0x00, 0x00, 0x00, 0x02, 0x36],
    parameter_start: 0x45d0,
    parameter_size: 586,
    led_lock_offset: 571,
    led_lock_asap: 108,
    object_count: 115,
    keys: &EIGHT_FOLD_KEYS,
};
const FOUR_FOLD_STATUS_LED: LedRole = external_led(54, 0x07e6, 226);
pub(crate) const FOUR_FOLD: Profile = Profile {
    application_id: "M-0083_A-0226-20-90A5",
    application: [0x00, 0x83, 0x02, 0x26, 0x20],
    hardware: [0x00, 0x00, 0x00, 0x00, 0x02, 0x38],
    parameter_start: 0x4510,
    parameter_size: 334,
    led_lock_offset: 319,
    led_lock_asap: 60,
    object_count: 67,
    keys: &[KeyProfile {
        number: 3,
        parameter_base: 106,
        command: switch(20, 0x074c),
        feedback: None,
        feedback_required: false,
        led: Some(FOUR_FOLD_STATUS_LED),
    }],
};
const SWITCH_TOGGLE_PARAMETERS: [(usize, u8); 4] = [(1, 0), (3, 29), (20, 2), (33, 0)];

/// Decodes only the profile's LED settings and their live group-object links.
pub(crate) fn status_led_diagnostics(
    profile: &Profile,
    baseline: &Baseline<'_>,
    expected_ia: u16,
) -> Result<StatusLedDiagnostics, ImageError> {
    let observed = system7_tables::decode(baseline.address_table, baseline.association_table)?;
    if observed.individual_address != expected_ia
        || baseline.parameters.len() != profile.parameter_size
    {
        return Err(ImageError::Scope(
            "The device address or parameter size does not match the status LED profile".into(),
        ));
    }
    let objects = group_object_image(profile, baseline.group_object_table, &observed)?;
    let read_parameter = |offset: usize| ParameterRead {
        address: profile.parameter_start + offset as u16,
        value: baseline.parameters[offset],
    };
    let read_object = |asap: u8| {
        let offset = HEADER_SIZE + DESCRIPTOR_SIZE * usize::from(asap);
        let descriptor = [
            objects[offset],
            objects[offset + 1],
            objects[offset + 2],
            objects[offset + 3],
        ];
        ObjectRead {
            asap,
            group_addresses: observed
                .associations
                .iter()
                .filter(|row| row.asap == asap)
                .map(|row| row.group_address)
                .collect(),
            communication_enabled: descriptor[2] & CONFIG_COMMUNICATION != 0,
            descriptor,
        }
    };
    let leds = profile
        .keys
        .iter()
        .filter_map(|key| {
            let led = key.led?;
            let mode = read_parameter(led.parameter_base);
            let on_color = read_parameter(led.parameter_base + 2);
            let off_color = read_parameter(led.parameter_base + 3);
            Some(LedRead {
                button: key.number,
                object: read_object(led.object.asap),
                raw_block: std::array::from_fn(|offset| {
                    baseline.parameters[led.parameter_base + offset]
                }),
                mode,
                function: match mode.value & LED_FUNCTION_MASK {
                    LED_INACTIVE => "inactive",
                    LED_EXTERNAL_OBJECT => "external_object",
                    LED_INTERNAL_OBJECT => "internal_object",
                    LED_BUTTON_ACTIVATION => "button_activation",
                    _ => "unknown",
                },
                on_color,
                on_color_name: color_name(on_color.value),
                off_color,
                off_color_name: color_name(off_color.value),
                blinking: read_parameter(led.parameter_base + 4),
                priority: read_parameter(led.parameter_base + 5),
                cyclic_read: read_parameter(led.parameter_base + 8),
            })
        })
        .collect();
    let power_return = read_parameter(profile.led_lock_offset - 1);
    Ok(StatusLedDiagnostics {
        application: profile.application_id,
        individual_address: observed.individual_address,
        led_lock: read_parameter(profile.led_lock_offset),
        led_lock_object: read_object(profile.led_lock_asap),
        orientation_mode: read_parameter(profile.led_lock_offset + 1),
        orientation_object: read_object(profile.led_lock_asap + 1),
        power_return,
        request_led_status_on_power_return: power_return.value & 0x04 != 0,
        leds,
    })
}

fn color_name(code: u8) -> &'static str {
    match code {
        0 => "off",
        1 => "red",
        2 => "green",
        _ => "unknown",
    }
}

/// Builds the three active table images over one authenticated device baseline.
/// The caller verifies the device, application identity, and load states.
pub(crate) fn prepare(
    profile: &Profile,
    baseline: &Baseline<'_>,
    expected_ia: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
    program_led_modes: bool,
    replace_status_led_from: Option<u16>,
) -> Result<DownloadImages, ImageError> {
    let observed = system7_tables::decode(baseline.address_table, baseline.association_table)?;
    if baseline.parameters.len() != profile.parameter_size {
        return Err(ImageError::Scope(format!(
            "expected {} parameter bytes for {}, got {}",
            profile.parameter_size,
            profile.application_id,
            baseline.parameters.len()
        )));
    }
    let mut group_object_table =
        group_object_image(profile, baseline.group_object_table, &observed)?;
    let replacement = replace_status_led_from
        .map(|expected_old| {
            status_led_replacement(profile, &observed, &group_object_table, links, expected_old)
        })
        .transpose()?;
    let scope = validate_links(
        profile,
        links,
        baseline.parameters,
        &observed,
        &group_object_table,
        program_led_modes,
    )?;
    let plan = system7_tables::plan_new_links_with_replacement(
        &observed,
        expected_ia,
        links,
        unavailable_groups,
        &scope.reused_links,
        replacement,
    )?;
    let flag_changes = apply_communication_flags(&mut group_object_table, &scope.changed_roles)?;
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
        parameter_changes: scope.parameter_changes,
        replacement,
    })
}

fn status_led_replacement(
    profile: &Profile,
    observed: &DecodedTables,
    object_table: &[u8],
    links: &[NewLink],
    expected_old: u16,
) -> Result<Replacement, ImageError> {
    let scope_error = || {
        ImageError::Scope(
            "Status LED replacement requires a single link for four-button MDT LED object 54"
                .into(),
        )
    };
    let [link] = links else {
        return Err(scope_error());
    };
    let role = FOUR_FOLD_STATUS_LED.object;
    if profile.application_id != FOUR_FOLD.application_id || link.asap != role.asap {
        return Err(scope_error());
    }
    let actual = observed_group(observed, object_table, role)?;
    if actual != expected_old {
        return Err(ImageError::Scope(format!(
            "Status LED object {} is linked to group 0x{actual:04x}, expected 0x{expected_old:04x}",
            role.asap
        )));
    }
    Ok(Replacement {
        asap: role.asap,
        old_group_address: expected_old,
        new_group_address: link.group_address,
    })
}

fn validate_links(
    profile: &Profile,
    links: &[NewLink],
    parameters: &[u8],
    observed: &DecodedTables,
    object_table: &[u8],
    program_led_modes: bool,
) -> Result<LinkScope, ImageError> {
    let lookup = |asap| {
        links
            .iter()
            .find(|link| link.asap == asap)
            .map(|link| link.group_address)
    };
    let mut scope = LinkScope {
        changed_roles: Vec::new(),
        reused_links: Vec::new(),
        parameter_changes: Vec::new(),
    };
    let mut groups = BTreeSet::new();
    for key in profile.keys {
        let command = lookup(key.command.asap);
        let status = key
            .feedback
            .and_then(|role| lookup(role.asap).map(|group| (role, group)));
        let led = key
            .led
            .and_then(|role| lookup(role.object.asap).map(|group| (role, group)));
        if command.is_none() && status.is_none() && led.is_none() {
            continue;
        }
        if command.is_some() && key.feedback_required && status.is_none() {
            return Err(ImageError::Scope(format!(
                "Button {} requires a feedback link",
                key.number
            )));
        }
        let command_group = match command {
            Some(group) => {
                scope.changed_roles.push(key.command);
                group
            }
            None if led.is_some() => observed_group(observed, object_table, key.command)?,
            None => {
                return Err(ImageError::Scope(format!(
                    "Button {} requires a switch link",
                    key.number
                )));
            }
        };
        let mut status_group = status.map(|(_, group)| group);
        if let Some((role, _)) = status {
            scope.changed_roles.push(role);
        }
        if let Some((role, group)) = led {
            let required_group = match (status_group, key.feedback, command) {
                (Some(new_feedback), _, _) => new_feedback,
                (None, Some(feedback), None) => {
                    let existing_feedback = observed_group(observed, object_table, feedback)?;
                    scope.reused_links.push(NewLink {
                        asap: role.object.asap,
                        group_address: existing_feedback,
                    });
                    existing_feedback
                }
                // A command-only profile can accept a new external status group
                // once the switch has a verified active link of its own.
                (None, None, None) => group,
                _ => {
                    return Err(ImageError::Scope(format!(
                        "Button {} LED requires either a matching feedback link or an existing command-only switch link",
                        key.number
                    )));
                }
            };
            if group != required_group {
                return Err(ImageError::Scope(format!(
                    "Button {} LED must use its matching feedback group",
                    key.number
                )));
            }
            status_group = Some(required_group);
            if let Some(change) = led_mode_change(
                profile,
                key.number,
                role,
                parameters[role.parameter_base],
                program_led_modes,
            )? {
                scope.parameter_changes.push(change);
            }
            scope.changed_roles.push(role.object);
        }
        if !groups.insert(command_group) || status_group.is_some_and(|group| !groups.insert(group))
        {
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
    }
    if scope.changed_roles.len() != links.len() {
        return Err(ImageError::Scope(
            "Requested links include an unsupported button object".into(),
        ));
    }
    Ok(scope)
}

fn led_mode_change(
    profile: &Profile,
    button: u8,
    role: LedRole,
    before: u8,
    program_led_modes: bool,
) -> Result<Option<ParameterChange>, ImageError> {
    let address = profile.parameter_start + role.parameter_base as u16;
    match before & LED_FUNCTION_MASK {
        LED_EXTERNAL_OBJECT => Ok(None),
        LED_INACTIVE | LED_INTERNAL_OBJECT | LED_BUTTON_ACTIVATION if program_led_modes => {
            // ETS numbers bits from the most significant end. This four-bit
            // field at BitOffset 4 occupies the low nibble.
            Ok(Some(ParameterChange {
                asap: role.object.asap,
                address,
                before,
                after: (before & !LED_FUNCTION_MASK) | LED_EXTERNAL_OBJECT,
            }))
        }
        LED_INACTIVE | LED_INTERNAL_OBJECT | LED_BUTTON_ACTIVATION => {
            Err(ImageError::Scope(format!(
                "Button {button} LED is not configured to use an external object. Use --configure-status-leds to include the mode change"
            )))
        }
        _ => Err(ImageError::Scope(format!(
            "Button {button} LED uses an unsupported mode in parameter 0x{address:04x}: 0x{before:02x}"
        ))),
    }
}

fn observed_group(
    observed: &DecodedTables,
    object_table: &[u8],
    role: ObjectRole,
) -> Result<u16, ImageError> {
    let mut rows = observed
        .associations
        .iter()
        .filter(|row| row.asap == role.asap);
    if let Some(row) = rows.next()
        && rows.next().is_none()
        && descriptor_config(object_table, role)? & CONFIG_COMMUNICATION != 0
    {
        return Ok(row.group_address);
    }
    Err(ImageError::Scope(format!(
        "Expected one active current association for ASAP {}",
        role.asap
    )))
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
        let config = descriptor_config(image, *role)?;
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

fn descriptor_config(image: &[u8], role: ObjectRole) -> Result<u8, ImageError> {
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
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(
        profile: &Profile,
        baseline: &Baseline<'_>,
        expected_ia: u16,
        links: &[NewLink],
        unavailable_groups: &BTreeSet<u16>,
    ) -> Result<DownloadImages, ImageError> {
        super::prepare(
            profile,
            baseline,
            expected_ia,
            links,
            unavailable_groups,
            false,
            None,
        )
    }

    const GROUP_OBJECT_TABLE_SIZE: usize = 464;
    const GROUP_OBJECT_ACTIVE_SIZE: usize = 463;
    const ADDRESS: [u8; 7] = [2, 0x12, 0x34, 0x02, 0x01, 0xa5, 0xa6];
    const ASSOCIATION: [u8; 5] = [1, 1, 34, 0xb5, 0xb6];
    const PARAMETERS: [u8; 586] = {
        let mut bytes = [0; 586];
        let mut i = 0;
        while i < 6 {
            let offset = 106 + i * 48;
            bytes[offset + 3] = 29;
            bytes[offset + 20] = 2;
            i += 1;
        }
        bytes[422] = 0x31;
        bytes[432] = 0x31;
        bytes[442] = 0x31;
        bytes[452] = 0x31;
        bytes[462] = 0x31;
        bytes[472] = 0x31;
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
        let roles = EIGHT_FOLD_KEYS
            .iter()
            .flat_map(|key| {
                [
                    Some(key.command),
                    key.feedback,
                    key.led.map(|led| led.object),
                ]
            })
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

    const RETROFIT_ADDRESSES: [u8; 17] = [
        8, 0x12, 0x34, 1, 0, 2, 0, 2, 0x10, 2, 0x20, 2, 0x30, 3, 0, 3, 0x10,
    ];
    const RETROFIT_ASSOCIATIONS: [u8; 17] =
        [8, 1, 40, 2, 50, 3, 51, 4, 60, 5, 61, 6, 70, 7, 71, 5, 98];

    fn retrofit_objects() -> [u8; GROUP_OBJECT_TABLE_SIZE] {
        let mut objects = object_image();
        for asap in [40, 50, 51, 60, 61, 70, 71, 98] {
            objects[5 + 4 * asap] |= CONFIG_COMMUNICATION;
        }
        objects
    }

    fn retrofit_baseline(objects: &[u8]) -> Baseline<'_> {
        Baseline {
            address_table: &RETROFIT_ADDRESSES,
            association_table: &RETROFIT_ASSOCIATIONS,
            ..baseline(objects)
        }
    }

    const SECOND_ROW_SWITCHES: [NewLink; 2] = [
        NewLink {
            asap: 20,
            group_address: 0x0400,
        },
        NewLink {
            asap: 30,
            group_address: 0x0401,
        },
    ];

    #[test]
    fn eight_fold_second_row_adds_only_the_two_switch_commands() {
        let mut objects = retrofit_objects();
        let images = prepare(
            &EIGHT_FOLD,
            &retrofit_baseline(&objects),
            0x1234,
            &SECOND_ROW_SWITCHES,
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(images.address_count, [10]);
        assert_eq!(
            images.association_table,
            [
                10, 8, 20, 9, 30, 1, 40, 2, 50, 3, 51, 4, 60, 5, 61, 6, 70, 7, 71, 5, 98
            ]
        );
        assert_eq!(
            images.flag_changes,
            [
                FlagChange {
                    asap: 20,
                    address: 0x4455,
                    before: 0x43,
                    after: 0x47
                },
                FlagChange {
                    asap: 30,
                    address: 0x447d,
                    before: 0x43,
                    after: 0x47
                },
            ]
        );
        objects[85] = 0x47;
        objects[125] = 0x47;
        assert_eq!(
            images.group_object_table,
            objects[..GROUP_OBJECT_ACTIVE_SIZE]
        );
        assert!(images.parameter_changes.is_empty());
    }

    #[test]
    fn eight_fold_second_row_requires_independent_toggle_and_rejects_other_objects() {
        let objects = retrofit_objects();
        let before = retrofit_baseline(&objects);
        for offset in [106 + 3, 154 + 20] {
            let mut parameters = PARAMETERS;
            parameters[offset] ^= 1;
            let altered = Baseline {
                parameters: &parameters,
                ..before
            };
            assert!(
                prepare(
                    &EIGHT_FOLD,
                    &altered,
                    0x1234,
                    &SECOND_ROW_SWITCHES,
                    &BTreeSet::new()
                )
                .is_err()
            );
        }
        for asap in [22, 31, 32, 93] {
            let outside_scope = [
                SECOND_ROW_SWITCHES[0],
                NewLink {
                    asap,
                    group_address: 0x0402,
                },
            ];
            assert!(
                prepare(
                    &EIGHT_FOLD,
                    &before,
                    0x1234,
                    &outside_scope,
                    &BTreeSet::new()
                )
                .is_err()
            );
        }
    }

    fn second_row_with_commands(objects: &mut [u8]) -> Baseline<'_> {
        for asap in [20, 30] {
            objects[5 + 4 * asap] |= CONFIG_COMMUNICATION;
        }
        Baseline {
            address_table: &[
                10, 0x12, 0x34, 1, 0, 2, 0, 2, 0x10, 2, 0x20, 2, 0x30, 3, 0, 3, 0x10, 4, 0, 4, 1,
            ],
            association_table: &[
                10, 8, 20, 9, 30, 1, 40, 2, 50, 3, 51, 4, 60, 5, 61, 6, 70, 7, 71, 5, 98,
            ],
            ..baseline(objects)
        }
    }

    #[test]
    fn eight_fold_second_row_adds_left_feedback_and_two_leds_without_touching_commands() {
        let mut objects = retrofit_objects();
        let right_feedback = 3 + 4 * 31;
        objects[right_feedback..right_feedback + 4].copy_from_slice(&[0x07, 0xa0, 0xd3, 0]);
        let before = second_row_with_commands(&mut objects);
        let links = [
            NewLink {
                asap: 21,
                group_address: 0x0402,
            },
            NewLink {
                asap: 94,
                group_address: 0x0402,
            },
            NewLink {
                asap: 95,
                group_address: 0x0403,
            },
        ];
        let images = prepare(&EIGHT_FOLD, &before, 0x1234, &links, &BTreeSet::new()).unwrap();

        assert_eq!(images.address_count, [12]);
        assert_eq!(
            images.association_table,
            [
                13, 8, 20, 10, 21, 9, 30, 1, 40, 2, 50, 3, 51, 4, 60, 5, 61, 6, 70, 7, 71, 10, 94,
                11, 95, 5, 98
            ]
        );
        assert_eq!(
            images
                .flag_changes
                .iter()
                .map(|change| (change.asap, change.address, change.before, change.after))
                .collect::<Vec<_>>(),
            [
                (21, 0x4459, 0xd3, 0xd7),
                (94, 0x457d, 0xd3, 0xd7),
                (95, 0x4581, 0xd3, 0xd7)
            ]
        );
        let mut expected = objects;
        for asap in [21, 94, 95] {
            expected[5 + 4 * asap] = 0xd7;
        }
        assert_eq!(
            images.group_object_table,
            expected[..GROUP_OBJECT_ACTIVE_SIZE]
        );
        assert!(images.parameter_changes.is_empty());
    }

    #[test]
    fn eight_fold_second_row_rejects_mismatched_and_already_used_status_groups() {
        let mut objects = retrofit_objects();
        let before = second_row_with_commands(&mut objects);
        let left_status = NewLink {
            asap: 21,
            group_address: 0x0402,
        };
        let left_led = NewLink {
            asap: 94,
            group_address: 0x0403,
        };
        let right_led = NewLink {
            asap: 95,
            group_address: 0x0401,
        };
        for links in [&[left_led][..], &[left_status, left_led], &[right_led]] {
            assert!(prepare(&EIGHT_FOLD, &before, 0x1234, links, &BTreeSet::new()).is_err());
        }
        let right_status = NewLink {
            asap: 95,
            group_address: 0x0403,
        };
        assert!(
            prepare(
                &EIGHT_FOLD,
                &before,
                0x1234,
                &[right_status],
                &BTreeSet::from([0x0403])
            )
            .is_err()
        );
    }

    #[test]
    fn eight_fold_second_row_reports_only_consented_external_mode_changes() {
        let mut objects = retrofit_objects();
        let mut parameters = PARAMETERS;
        parameters[422..426].copy_from_slice(&[0xb4, 0x52, 0x02, 0x01]);
        parameters[432..436].copy_from_slice(&[0x72, 0x60, 0x01, 0x00]);
        let before = Baseline {
            parameters: &parameters,
            ..second_row_with_commands(&mut objects)
        };
        let links = [
            NewLink {
                asap: 21,
                group_address: 0x0402,
            },
            NewLink {
                asap: 94,
                group_address: 0x0402,
            },
            NewLink {
                asap: 95,
                group_address: 0x0403,
            },
        ];
        let read = status_led_diagnostics(&EIGHT_FOLD, &before, 0x1234).unwrap();
        assert_eq!(read.leds[0].object.asap, 94);
        assert_eq!(read.leds[0].mode.address, 0x4776);
        assert_eq!(read.leds[1].object.asap, 95);
        assert_eq!(read.leds[1].mode.address, 0x4780);
        assert!(prepare(&EIGHT_FOLD, &before, 0x1234, &links, &BTreeSet::new()).is_err());
        let images = super::prepare(
            &EIGHT_FOLD,
            &before,
            0x1234,
            &links,
            &BTreeSet::new(),
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            images.parameter_changes,
            [
                ParameterChange {
                    asap: 94,
                    address: 0x4776,
                    before: 0xb4,
                    after: 0xb1
                },
                ParameterChange {
                    asap: 95,
                    address: 0x4780,
                    before: 0x72,
                    after: 0x71
                },
            ]
        );
    }

    #[test]
    fn diagnostic_reads_low_nibble_mode_colors_lock_and_active_associations() {
        let mut objects = retrofit_objects();
        objects[5 + 4 * 108] |= CONFIG_COMMUNICATION;
        let mut parameters = PARAMETERS;
        let raw_led = [0x11, 0, 2, 1, 0, 1, 2, 0, 0, 0xa6];
        parameters[462..472].copy_from_slice(&raw_led);
        parameters[570..573].copy_from_slice(&[0x04, 1, 2]);
        let before = Baseline {
            association_table: &[2, 5, 98, 1, 108],
            parameters: &parameters,
            ..retrofit_baseline(&objects)
        };
        let report = status_led_diagnostics(&EIGHT_FOLD, &before, 0x1234).unwrap();
        let led = report
            .leds
            .iter()
            .find(|led| led.object.asap == 98)
            .unwrap();
        assert_eq!(led.raw_block, raw_led);
        assert_eq!(led.mode.address, 0x479e);
        assert_eq!(led.mode.value, 0x11);
        assert_eq!(led.function, "external_object");
        assert_eq!(led.on_color.address, 0x47a0);
        assert_eq!(led.on_color_name, "green");
        assert_eq!(led.off_color_name, "red");
        assert_eq!(led.priority.value, 1);
        assert_eq!(led.object.group_addresses, [0x0230]);
        assert!(led.object.communication_enabled);
        assert_eq!(report.led_lock.address, 0x480b);
        assert_eq!(report.led_lock_object.group_addresses, [0x0100]);
        assert_eq!(report.orientation_mode.address, 0x480c);
        assert!(report.request_led_status_on_power_return);
    }

    #[test]
    fn retrofits_three_leds_with_one_new_feedback_group_and_two_existing_feedback_groups() {
        let objects = retrofit_objects();
        let links = [
            NewLink {
                asap: 97,
                group_address: 0x0210,
            },
            NewLink {
                asap: 99,
                group_address: 0x0310,
            },
            NewLink {
                asap: 96,
                group_address: 0x0101,
            },
            NewLink {
                asap: 41,
                group_address: 0x0101,
            },
        ];
        let images = prepare(
            &EIGHT_FOLD,
            &retrofit_baseline(&objects),
            0x1234,
            &links,
            &BTreeSet::from([0x0210, 0x0310]),
        )
        .unwrap();
        assert_eq!(images.address_count, [9]);
        assert_eq!(
            images.address_entries,
            [1, 0, 1, 1, 2, 0, 2, 0x10, 2, 0x20, 2, 0x30, 3, 0, 3, 0x10]
        );
        assert_eq!(
            images.association_table,
            [
                12, 1, 40, 2, 41, 3, 50, 4, 51, 5, 60, 6, 61, 7, 70, 8, 71, 2, 96, 4, 97, 6, 98, 8,
                99
            ]
        );
        let actual_changes: Vec<_> = images
            .flag_changes
            .iter()
            .map(|change| (change.asap, change.address, change.before, change.after))
            .collect();
        assert_eq!(
            actual_changes,
            [
                (41, 0x44a9, 0xd3, 0xd7),
                (96, 0x4585, 0xd3, 0xd7),
                (97, 0x4589, 0xd3, 0xd7),
                (99, 0x4591, 0xd3, 0xd7),
            ]
        );
        let mut expected = objects;
        for (_, address, _, after) in actual_changes {
            expected[usize::from(address - 0x4400)] = after;
        }
        assert_eq!(
            images.group_object_table,
            expected[..GROUP_OBJECT_ACTIVE_SIZE]
        );
        assert!(images.parameter_changes.is_empty());
    }

    #[test]
    fn led_mode_programming_requires_consent_and_reports_only_selected_mode_octets() {
        let objects = retrofit_objects();
        let mut parameters = PARAMETERS;
        parameters[442..446].copy_from_slice(&[0x74, 0x52, 0x02, 0x01]);
        parameters[452..456].copy_from_slice(&[0xa2, 0x60, 0x01, 0x00]);
        parameters[462] = 0x71;
        parameters[472..476].copy_from_slice(&[0x10, 0x72, 0x02, 0x00]);
        let before = Baseline {
            parameters: &parameters,
            ..retrofit_baseline(&objects)
        };
        let links = [
            NewLink {
                asap: 41,
                group_address: 0x0101,
            },
            NewLink {
                asap: 96,
                group_address: 0x0101,
            },
            NewLink {
                asap: 97,
                group_address: 0x0210,
            },
            NewLink {
                asap: 99,
                group_address: 0x0310,
            },
        ];
        let unavailable = BTreeSet::from([0x0210, 0x0310]);
        let refusal = prepare(&EIGHT_FOLD, &before, 0x1234, &links, &unavailable).unwrap_err();
        assert!(refusal.to_string().contains("--configure-status-leds"));
        let images = super::prepare(
            &EIGHT_FOLD,
            &before,
            0x1234,
            &links,
            &unavailable,
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            images.parameter_changes,
            [
                ParameterChange {
                    asap: 96,
                    address: 0x478a,
                    before: 0x74,
                    after: 0x71
                },
                ParameterChange {
                    asap: 97,
                    address: 0x4794,
                    before: 0xa2,
                    after: 0xa1
                },
                ParameterChange {
                    asap: 99,
                    address: 0x47a8,
                    before: 0x10,
                    after: 0x11
                },
            ]
        );
    }

    #[test]
    fn refuses_led_reuse_when_its_feedback_or_live_role_is_unproven() {
        let objects = retrofit_objects();
        let before = retrofit_baseline(&objects);
        let intended = NewLink {
            asap: 97,
            group_address: 0x0210,
        };
        let plan = |before: &Baseline<'_>, link| {
            prepare(&EIGHT_FOLD, before, 0x1234, &[link], &BTreeSet::new())
        };
        assert!(
            plan(
                &before,
                NewLink {
                    group_address: 0x0310,
                    ..intended
                }
            )
            .is_err()
        );

        for association_table in [
            &[1, 2, 50][..],
            &[3, 2, 50, 3, 51, 5, 51][..],
            &[1, 3, 51][..],
        ] {
            let altered = Baseline {
                association_table,
                ..before
            };
            assert!(plan(&altered, intended).is_err());
        }
        let mut disabled = objects;
        disabled[5 + 4 * 51] &= !CONFIG_COMMUNICATION;
        let altered = Baseline {
            group_object_table: &disabled,
            ..before
        };
        assert!(plan(&altered, intended).is_err());

        let mut wrong_led = objects;
        wrong_led[4 + 4 * 97] ^= 1;
        let altered = Baseline {
            group_object_table: &wrong_led,
            ..before
        };
        assert!(plan(&altered, intended).is_err());

        let mut internal_led = PARAMETERS;
        internal_led[452] = 0x12;
        let altered = Baseline {
            parameters: &internal_led,
            ..before
        };
        assert!(plan(&altered, intended).is_err());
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
    fn four_fold_refuses_out_of_scope_links_and_mismatched_button_roles() {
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

    #[test]
    fn four_fold_retrofits_external_status_without_changing_switch_or_feedback() {
        let mut objects = four_fold_objects();
        objects[85] |= CONFIG_COMMUNICATION;
        objects[89] |= CONFIG_COMMUNICATION;
        let mut parameters = FOUR_FOLD_PARAMETERS;
        parameters[226] = 0xd1;
        let before = Baseline {
            address_table: &[3, 0x12, 0x34, 2, 1, 3, 1],
            association_table: &[2, 1, 20, 2, 21],
            group_object_table: &objects,
            parameters: &parameters,
        };
        let link = NewLink {
            asap: 54,
            group_address: 0x0100,
        };
        let images = prepare(&FOUR_FOLD, &before, 0x1234, &[link], &BTreeSet::new()).unwrap();
        assert_eq!(images.address_count, [4]);
        assert_eq!(images.address_entries, [1, 0, 2, 1, 3, 1]);
        assert_eq!(images.association_table, [3, 2, 20, 3, 21, 1, 54]);
        assert_eq!(
            images.flag_changes,
            [FlagChange {
                asap: 54,
                address: 0x44dd,
                before: 0xd3,
                after: 0xd7,
            }]
        );
        let mut expected = objects;
        expected[221] = 0xd7;
        assert_eq!(images.group_object_table, expected[..271]);
        assert!(images.parameter_changes.is_empty());
    }

    #[test]
    fn four_fold_external_status_requires_a_fresh_group_and_active_switch_and_led_roles() {
        let mut objects = four_fold_objects();
        objects[85] |= CONFIG_COMMUNICATION;
        let mut parameters = FOUR_FOLD_PARAMETERS;
        parameters[226] = 0x01;
        let before = Baseline {
            address_table: &[3, 0x12, 0x34, 2, 1, 3, 1],
            association_table: &[2, 1, 20, 2, 21],
            group_object_table: &objects,
            parameters: &parameters,
        };
        let link = NewLink {
            asap: 54,
            group_address: 0x0100,
        };
        let plan = |before: &Baseline<'_>, link| {
            prepare(&FOUR_FOLD, before, 0x1234, &[link], &BTreeSet::new())
        };
        assert!(
            plan(
                &before,
                NewLink {
                    group_address: 0x0301,
                    ..link
                }
            )
            .is_err()
        );
        let unavailable = BTreeSet::from([link.group_address]);
        assert!(prepare(&FOUR_FOLD, &before, 0x1234, &[link], &unavailable).is_err());

        let missing_command = Baseline {
            association_table: &[1, 2, 21],
            ..before
        };
        assert!(plan(&missing_command, link).is_err());
        let disabled_objects = four_fold_objects();
        let inactive_command = Baseline {
            group_object_table: &disabled_objects,
            ..before
        };
        assert!(plan(&inactive_command, link).is_err());

        let mut inactive_led_parameters = parameters;
        inactive_led_parameters[226] = 0x04;
        let wrong_mode = Baseline {
            parameters: &inactive_led_parameters,
            ..before
        };
        assert!(plan(&wrong_mode, link).is_err());
        let permitted = super::prepare(
            &FOUR_FOLD,
            &wrong_mode,
            0x1234,
            &[link],
            &BTreeSet::new(),
            true,
            None,
        )
        .unwrap();
        assert_eq!(
            permitted.parameter_changes,
            [ParameterChange {
                asap: 54,
                address: 0x45f2,
                before: 0x04,
                after: 0x01
            }]
        );

        let mut unknown_parameters = parameters;
        unknown_parameters[226] = 0x03;
        let unknown = Baseline {
            parameters: &unknown_parameters,
            ..before
        };
        let refusal = super::prepare(
            &FOUR_FOLD,
            &unknown,
            0x1234,
            &[link],
            &BTreeSet::new(),
            true,
            None,
        )
        .unwrap_err();
        assert!(refusal.to_string().contains("unsupported mode"));
    }

    const REPLACEMENT_DESTINATION: NewLink = NewLink {
        asap: 54,
        group_address: 0x0100,
    };
    const REPLACEMENT_OLD: u16 = 0x0301;

    #[test]
    fn four_fold_replaces_only_the_pinned_led_association() {
        let mut objects = four_fold_objects();
        for offset in [85, 89, 221] {
            objects[offset] |= CONFIG_COMMUNICATION;
        }
        let mut parameters = FOUR_FOLD_PARAMETERS;
        parameters[226] = 0xd1;
        let before = Baseline {
            address_table: &[3, 0x12, 0x34, 2, 1, 3, 1],
            association_table: &[3, 1, 20, 2, 21, 2, 54],
            group_object_table: &objects,
            parameters: &parameters,
        };
        let images = super::prepare(
            &FOUR_FOLD,
            &before,
            0x1234,
            &[REPLACEMENT_DESTINATION],
            &BTreeSet::from([REPLACEMENT_OLD]),
            false,
            Some(REPLACEMENT_OLD),
        )
        .unwrap();
        assert_eq!(images.address_count, [4]);
        assert_eq!(images.address_entries, [1, 0, 2, 1, 3, 1]);
        assert_eq!(images.association_table, [3, 2, 20, 3, 21, 1, 54]);
        assert_eq!(images.group_object_table, objects[..271]);
        assert!(images.flag_changes.is_empty());
        assert!(images.parameter_changes.is_empty());
        assert_eq!(
            images.replacement,
            Some(Replacement {
                asap: 54,
                old_group_address: REPLACEMENT_OLD,
                new_group_address: REPLACEMENT_DESTINATION.group_address,
            })
        );
    }

    #[test]
    fn four_fold_refuses_unpinned_ambiguous_or_occupied_led_replacement() {
        let mut objects = four_fold_objects();
        objects[85] |= CONFIG_COMMUNICATION;
        objects[221] |= CONFIG_COMMUNICATION;
        let mut parameters = FOUR_FOLD_PARAMETERS;
        parameters[226] = 0x01;
        let before = Baseline {
            address_table: &[3, 0x12, 0x34, 2, 1, 3, 1],
            association_table: &[2, 1, 20, 2, 54],
            group_object_table: &objects,
            parameters: &parameters,
        };
        let plan = |before: &Baseline<'_>, expected, links: &[NewLink]| {
            super::prepare(
                &FOUR_FOLD,
                before,
                0x1234,
                links,
                &BTreeSet::new(),
                false,
                Some(expected),
            )
        };
        let links = [REPLACEMENT_DESTINATION];
        assert!(prepare(&FOUR_FOLD, &before, 0x1234, &links, &BTreeSet::new()).is_err());
        assert!(
            plan(&before, 0x0201, &links)
                .unwrap_err()
                .to_string()
                .contains("expected")
        );
        for association_table in [
            &[3, 1, 20, 1, 54, 2, 54][..],
            &[1, 2, 54][..],
            &[1, 1, 20][..],
        ] {
            let altered = Baseline {
                association_table,
                ..before
            };
            assert!(plan(&altered, REPLACEMENT_OLD, &links).is_err());
        }
        assert!(
            plan(
                &before,
                REPLACEMENT_OLD,
                &[NewLink {
                    group_address: 0x0201,
                    ..REPLACEMENT_DESTINATION
                }]
            )
            .is_err()
        );
        assert!(
            plan(
                &before,
                REPLACEMENT_OLD,
                &[FOUR_FOLD_COMMAND, REPLACEMENT_DESTINATION]
            )
            .is_err()
        );
        let mut inactive = objects;
        inactive[221] &= !CONFIG_COMMUNICATION;
        let altered = Baseline {
            group_object_table: &inactive,
            ..before
        };
        assert!(plan(&altered, REPLACEMENT_OLD, &links).is_err());
    }
}
