//! Offline decoding for MDT BE-TA55P8.02 application M-0083_A-0224-20-FC8F.
//!
//! The product data defines the absolute table segments and capacities for
//! mask 0x0705. The format is the classic BIM M112 layout: Resources
//! §§4.16.3.1/4.16.11 and §§4.17.3.1/4.17.9. See the original readbacks in
//! https://github.com/calimero-project/calimero-tools/issues/11 and
//! https://github.com/KNXBench-Labs/KNXBench/blob/main/docs/research/commissioning/19-application-download-to-a-mask-0701h-bim-m112-device.md.
//! Callers must establish the device and application identity independently.

use std::{collections::BTreeSet, fmt};

use serde::Serialize;

pub(crate) const MASK_VERSION: u16 = 0x0705;
pub(crate) const APPLICATION_ID: &str = "M-0083_A-0224-20-FC8F";
pub(crate) const ADDRESS_TABLE_START: u16 = 0x4000;
pub(crate) const ADDRESS_TABLE_SIZE: usize = 513;
pub(crate) const ASSOCIATION_TABLE_START: u16 = 0x4201;
pub(crate) const ASSOCIATION_TABLE_SIZE: usize = 511;
const MAX_GROUP_ADDRESSES: usize = u8::MAX as usize - 1;
const MAX_ASSOCIATIONS: usize = u8::MAX as usize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct DecodedTables {
    pub(crate) individual_address: u16,
    /// Ascending numeric group addresses. TSAP 1 names the first entry.
    pub(crate) group_addresses: Vec<u16>,
    /// In device table order. This preserves association precedence.
    pub(crate) associations: Vec<Association>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Association {
    pub(crate) tsap: u8,
    pub(crate) asap: u8,
    pub(crate) group_address: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NewLink {
    pub(crate) asap: u8,
    pub(crate) group_address: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Replacement {
    pub(crate) asap: u8,
    pub(crate) old_group_address: u16,
    pub(crate) new_group_address: u16,
}

impl Replacement {
    fn new_link(self) -> NewLink {
        NewLink {
            asap: self.asap,
            group_address: self.new_group_address,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NewLinksPlan {
    pub(crate) new_links: Vec<NewLink>,
    pub(crate) projected_tables: DecodedTables,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableError(String);

impl fmt::Display for TableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for TableError {}

/// Accepts either a complete active prefix or a full segment from each start
/// address. Bytes past the active entries are outside this decoder's scope.
pub(crate) fn decode(
    address_table: &[u8],
    association_table: &[u8],
) -> Result<DecodedTables, TableError> {
    let address_entries = entries("address", address_table, ADDRESS_TABLE_SIZE)?;
    let (individual_address, addresses) = address_entries
        .split_first_chunk::<2>()
        .ok_or_else(|| TableError("address table has no individual address entry".into()))?;
    let individual_address = u16::from_be_bytes(*individual_address);

    let group_addresses: Vec<u16> = addresses
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
        .collect();
    if group_addresses.first() == Some(&0) {
        return Err(TableError(
            "address table contains broadcast address zero".into(),
        ));
    }
    if group_addresses.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(TableError(
            "group addresses must be unique and strictly ascending".into(),
        ));
    }

    let association_entries = entries("association", association_table, ASSOCIATION_TABLE_SIZE)?;
    let mut associations = Vec::with_capacity(association_entries.len() / 2);
    let mut seen = BTreeSet::new();
    for (row, &[tsap, asap]) in association_entries.as_chunks::<2>().0.iter().enumerate() {
        let group_address = usize::from(tsap)
            .checked_sub(1)
            .and_then(|index| group_addresses.get(index))
            .copied()
            .ok_or_else(|| {
                TableError(format!(
                    "association entry {} refers to missing TSAP {tsap}",
                    row + 1
                ))
            })?;
        if !seen.insert((tsap, asap)) {
            return Err(TableError(format!(
                "association entry {} duplicates TSAP {tsap} and ASAP {asap}",
                row + 1
            )));
        }
        associations.push(Association {
            tsap,
            asap,
            group_address,
        });
    }

    Ok(DecodedTables {
        individual_address,
        group_addresses,
        associations,
    })
}

/// Projects add-only links over the observed tables of the expected device.
/// The caller supplies addresses used or reserved elsewhere in the installation.
/// The caller also verifies that selected object numbers exist and have the
/// desired application flags. This result describes associations, their
/// precedence, and table capacity only.
pub(crate) fn plan_new_links(
    baseline: &DecodedTables,
    expected_individual_address: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
) -> Result<NewLinksPlan, TableError> {
    plan_new_links_with_reuse(
        baseline,
        expected_individual_address,
        links,
        unavailable_groups,
        &[],
    )
}

/// Also accepts specific links to observed groups when the caller has already
/// verified the new object's role and the existing group's purpose.
pub(crate) fn plan_new_links_with_reuse(
    baseline: &DecodedTables,
    expected_individual_address: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
    allowed_existing: &[NewLink],
) -> Result<NewLinksPlan, TableError> {
    plan_new_links_with_replacement(
        baseline,
        expected_individual_address,
        links,
        unavailable_groups,
        allowed_existing,
        None,
    )
}

/// Accepts a single replacement authorized by the caller's application profile.
/// The original address stays in the address table and all other links retain their order.
pub(crate) fn plan_new_links_with_replacement(
    baseline: &DecodedTables,
    expected_individual_address: u16,
    links: &[NewLink],
    unavailable_groups: &BTreeSet<u16>,
    allowed_existing: &[NewLink],
    replacement: Option<Replacement>,
) -> Result<NewLinksPlan, TableError> {
    if baseline.individual_address != expected_individual_address {
        return Err(TableError(format!(
            "address table belongs to individual address 0x{:04x}, expected 0x{expected_individual_address:04x}",
            baseline.individual_address
        )));
    }
    if links.is_empty() {
        return Err(TableError("no new associations were requested".into()));
    }
    if let Some(replacement) = replacement {
        validate_replacement(baseline, links, allowed_existing, replacement)?;
    }
    if links.len() - usize::from(replacement.is_some())
        > MAX_ASSOCIATIONS.saturating_sub(baseline.associations.len())
    {
        return Err(TableError(
            "new associations would exceed table capacity".into(),
        ));
    }
    if baseline
        .associations
        .windows(2)
        .any(|pair| pair[0].asap > pair[1].asap)
    {
        return Err(TableError(
            "observed associations are outside the supported ASAP-grouped order".into(),
        ));
    }

    let occupied_objects: BTreeSet<u8> = baseline.associations.iter().map(|row| row.asap).collect();
    let mut new_objects = BTreeSet::new();
    let mut new_groups = BTreeSet::new();
    for &link in links {
        let NewLink {
            asap,
            group_address,
        } = link;
        if !new_objects.insert(asap) {
            return Err(TableError(format!(
                "more than one new association requested for ASAP {asap}"
            )));
        }
        if occupied_objects.contains(&asap)
            && !replacement.is_some_and(|replacement| replacement.new_link() == link)
        {
            return Err(TableError(format!(
                "ASAP {asap} already has an observed association"
            )));
        }
        if group_address == 0 {
            return Err(TableError(
                "group address zero is reserved for broadcast".into(),
            ));
        }
        let group_is_observed = baseline
            .group_addresses
            .binary_search(&group_address)
            .is_ok();
        if allowed_existing.contains(&link) {
            if !group_is_observed {
                return Err(TableError(format!(
                    "requested reuse for ASAP {asap} refers to group address 0x{group_address:04x}, which was not observed on the device"
                )));
            }
            continue;
        }
        if group_is_observed || unavailable_groups.contains(&group_address) {
            return Err(TableError(format!(
                "group address 0x{group_address:04x} is already used or reserved"
            )));
        }
        new_groups.insert(group_address);
    }

    if new_groups.len() > MAX_GROUP_ADDRESSES.saturating_sub(baseline.group_addresses.len()) {
        return Err(TableError(
            "new group addresses would exceed table capacity".into(),
        ));
    }
    let mut group_addresses = baseline.group_addresses.clone();
    group_addresses.extend(new_groups);
    group_addresses.sort_unstable();
    let original_links = baseline.associations.iter().map(|row| NewLink {
        asap: row.asap,
        group_address: replacement
            .filter(|replacement| replacement.asap == row.asap)
            .map_or(row.group_address, |replacement| {
                replacement.new_group_address
            }),
    });
    let additions = links
        .iter()
        .copied()
        .filter(|&link| !replacement.is_some_and(|replacement| replacement.new_link() == link));
    let mut ordered_links: Vec<_> = original_links.chain(additions).collect();
    // The product defaults group rows by ASAP. A stable sort retains the
    // observed first association and order within every existing group.
    ordered_links.sort_by_key(|link| link.asap);
    let associations = ordered_links
        .into_iter()
        .map(
            |NewLink {
                 asap,
                 group_address,
             }| {
                let tsap = match group_addresses.binary_search(&group_address) {
                    Ok(index) => u8::try_from(index + 1).map_err(|_| {
                        TableError(
                            "projected group address index would exceed table capacity".into(),
                        )
                    })?,
                    Err(_) => {
                        return Err(TableError(
                            "observed association references a missing group address".into(),
                        ));
                    }
                };
                Ok(Association {
                    tsap,
                    asap,
                    group_address,
                })
            },
        )
        .collect::<Result<Vec<_>, _>>()?;

    Ok(NewLinksPlan {
        new_links: links.to_vec(),
        projected_tables: DecodedTables {
            individual_address: baseline.individual_address,
            group_addresses,
            associations,
        },
    })
}

fn validate_replacement(
    baseline: &DecodedTables,
    links: &[NewLink],
    allowed_existing: &[NewLink],
    replacement: Replacement,
) -> Result<(), TableError> {
    let desired = replacement.new_link();
    if !links.contains(&desired) || allowed_existing.contains(&desired) {
        return Err(TableError(
            "replacement must match a requested link to a fresh group address".into(),
        ));
    }
    let mut observed = baseline
        .associations
        .iter()
        .filter(|row| row.asap == replacement.asap);
    if observed.next().map(|row| row.group_address) != Some(replacement.old_group_address)
        || observed.next().is_some()
    {
        return Err(TableError(format!(
            "ASAP {} must have exactly one observed association to group address 0x{:04x} before replacement",
            replacement.asap, replacement.old_group_address
        )));
    }
    Ok(())
}

fn entries<'a>(name: &str, table: &'a [u8], capacity: usize) -> Result<&'a [u8], TableError> {
    if table.len() > capacity {
        return Err(TableError(format!(
            "{name} table has {} bytes, exceeding its {capacity}-byte segment",
            table.len()
        )));
    }
    let (&count, remaining) = table
        .split_first()
        .ok_or_else(|| TableError(format!("{name} table has no count byte")))?;
    remaining.get(..2 * usize::from(count)).ok_or_else(|| {
        TableError(format!(
            "{name} table announces {count} entries requiring {} bytes, received {}",
            1 + 2 * usize::from(count),
            table.len()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_individual_address_full_width_groups_and_precedence() {
        let tables = decode(
            &[3, 0x92, 0x32, 0x01, 0xa2, 0x81, 0x00],
            &[3, 2, 0, 1, 0, 1, 77],
        )
        .unwrap();

        assert_eq!(tables.individual_address, 0x9232);
        assert_eq!(tables.group_addresses, [0x01a2, 0x8100]);
        assert_eq!(
            tables.associations,
            [
                Association {
                    tsap: 2,
                    asap: 0,
                    group_address: 0x8100,
                },
                Association {
                    tsap: 1,
                    asap: 0,
                    group_address: 0x01a2,
                },
                Association {
                    tsap: 1,
                    asap: 77,
                    group_address: 0x01a2,
                },
            ]
        );
    }

    #[test]
    fn accepts_inactive_segment_tail_and_an_individual_address_without_links() {
        let mut addresses = vec![0xa5; ADDRESS_TABLE_SIZE];
        addresses[..3].copy_from_slice(&[1, 0x23, 0x45]);
        let mut associations = vec![0xa5; ASSOCIATION_TABLE_SIZE];
        associations[0] = 0;
        let tables = decode(&addresses, &associations).unwrap();

        assert_eq!(tables.individual_address, 0x2345);
        assert!(tables.group_addresses.is_empty());
        assert!(tables.associations.is_empty());
    }

    #[test]
    fn accepts_full_entry_counts_and_the_highest_tsap() {
        let mut addresses = vec![u8::MAX, 0x43, 0x21];
        for address in 1..=254u16 {
            addresses.extend_from_slice(&address.to_be_bytes());
        }
        let mut associations = vec![u8::MAX];
        for tsap in 1..=254 {
            associations.extend_from_slice(&[tsap, 0]);
        }
        associations.extend_from_slice(&[254, u8::MAX]);
        let tables = decode(&addresses, &associations).unwrap();

        assert_eq!(tables.individual_address, 0x4321);
        assert_eq!(tables.group_addresses.len(), 254);
        assert_eq!(tables.associations.len(), 255);
        assert_eq!(tables.associations.last().unwrap().group_address, 254);
    }

    #[test]
    fn rejects_truncated_and_oversized_segments() {
        for addresses in [&[][..], &[1, 0x11][..], &[2, 0x11, 0x32, 0x01][..]] {
            assert!(decode(addresses, &[0]).is_err());
        }
        for associations in [&[][..], &[1, 1][..], &[2, 1, 0, 1][..]] {
            assert!(decode(&[2, 0x11, 0x32, 0x01, 0xa2], associations).is_err());
        }
        assert!(decode(&[0; ADDRESS_TABLE_SIZE + 1], &[0]).is_err());
        assert!(decode(&[1, 0x11, 0x32], &[0; ASSOCIATION_TABLE_SIZE + 1]).is_err());
    }

    #[test]
    fn rejects_unusable_counts_addresses_and_associations() {
        assert!(decode(&[0], &[0]).is_err());
        assert!(decode(&[2, 0x11, 0x32, 0, 0], &[0]).is_err());
        assert!(decode(&[3, 0x11, 0x32, 0, 2, 0, 1], &[0]).is_err());
        assert!(decode(&[3, 0x11, 0x32, 0, 1, 0, 1], &[0]).is_err());
        let addresses = [2, 0x11, 0x32, 0, 1];
        assert!(decode(&addresses, &[1, 0, 0]).is_err());
        assert!(decode(&addresses, &[1, 2, 0]).is_err());
        assert!(decode(&addresses, &[2, 1, 0, 1, 0]).is_err());
    }

    fn snapshot() -> DecodedTables {
        decode(
            &[3, 0x11, 0x32, 0x02, 0x40, 0x02, 0x45],
            &[3, 2, 8, 1, 8, 1, 34],
        )
        .unwrap()
    }

    #[test]
    fn projects_new_links_with_shared_and_distinct_groups_without_changing_precedence() {
        let baseline = snapshot();
        let links = [
            NewLink {
                asap: 61,
                group_address: 0x0243,
            },
            NewLink {
                asap: 98,
                group_address: 0x0243,
            },
            NewLink {
                asap: 77,
                group_address: 0x023f,
            },
        ];
        let plan = plan_new_links(&baseline, 0x1132, &links, &BTreeSet::new()).unwrap();
        assert_eq!(plan.new_links, links);
        assert_eq!(plan.projected_tables.individual_address, 0x1132);
        assert_eq!(
            plan.projected_tables.group_addresses,
            [0x023f, 0x0240, 0x0243, 0x0245]
        );
        let projected: Vec<_> = plan
            .projected_tables
            .associations
            .iter()
            .map(|row| (row.tsap, row.asap, row.group_address))
            .collect();
        assert_eq!(
            projected,
            [
                (4, 8, 0x0245),
                (2, 8, 0x0240),
                (2, 34, 0x0240),
                (3, 61, 0x0243),
                (1, 77, 0x023f),
                (3, 98, 0x0243),
            ]
        );
        assert_eq!(baseline, snapshot());
    }

    #[test]
    fn refuses_occupied_objects_reserved_groups_and_wrong_device() {
        let baseline = snapshot();
        let new_link = NewLink {
            asap: 61,
            group_address: 0x0243,
        };
        let reserved = BTreeSet::from([0x0250]);
        let invalid_links = [
            NewLink {
                asap: 8,
                ..new_link
            },
            NewLink {
                group_address: 0x0240,
                ..new_link
            },
            NewLink {
                group_address: 0x0250,
                ..new_link
            },
            NewLink {
                group_address: 0,
                ..new_link
            },
        ];
        for link in invalid_links {
            assert!(plan_new_links(&baseline, 0x1132, &[link], &reserved).is_err());
        }
        assert!(plan_new_links(&baseline, 0x1132, &[new_link, new_link], &reserved).is_err());
        assert!(plan_new_links(&baseline, 0x1132, &[], &reserved).is_err());
        assert!(plan_new_links(&baseline, 0x1133, &[new_link], &reserved).is_err());
    }

    #[test]
    fn approved_reuse_keeps_address_entries_and_existing_association_order() {
        let baseline = snapshot();
        let led = NewLink {
            asap: 98,
            group_address: 0x0240,
        };
        let reserved = BTreeSet::from([led.group_address]);
        let plan = plan_new_links_with_reuse(&baseline, 0x1132, &[led], &reserved, &[led]).unwrap();

        assert_eq!(
            plan.projected_tables.group_addresses,
            baseline.group_addresses
        );
        assert_eq!(
            plan.projected_tables.associations[..baseline.associations.len()],
            baseline.associations
        );
        assert_eq!(
            plan.projected_tables.associations.last(),
            Some(&Association {
                tsap: 1,
                asap: 98,
                group_address: 0x0240,
            })
        );
        assert!(plan_new_links(&baseline, 0x1132, &[led], &reserved).is_err());
    }

    #[test]
    fn reuse_requires_an_exact_pair_an_observed_group_and_a_free_object() {
        let baseline = snapshot();
        let led = NewLink {
            asap: 98,
            group_address: 0x0240,
        };
        let requested_other_led = NewLink { asap: 99, ..led };
        let requested_other_group = NewLink {
            group_address: 0x0245,
            ..led
        };
        for link in [requested_other_led, requested_other_group] {
            assert!(
                plan_new_links_with_reuse(&baseline, 0x1132, &[link], &BTreeSet::new(), &[led])
                    .unwrap_err()
                    .to_string()
                    .contains("already used or reserved")
            );
        }

        let requested_missing_group = NewLink {
            group_address: 0x0243,
            ..led
        };
        let occupied = NewLink { asap: 8, ..led };
        for (link, message) in [
            (requested_missing_group, "which was not observed"),
            (occupied, "already has an observed association"),
        ] {
            assert!(
                plan_new_links_with_reuse(&baseline, 0x1132, &[link], &BTreeSet::new(), &[link])
                    .unwrap_err()
                    .to_string()
                    .contains(message)
            );
        }
    }

    #[test]
    fn replaces_only_the_matching_association_and_keeps_the_old_address() {
        let baseline = decode(
            &[3, 0x11, 0x32, 0x02, 0x40, 0x02, 0x45],
            &[5, 2, 8, 1, 8, 1, 34, 1, 54, 2, 60],
        )
        .unwrap();
        let replacement = Replacement {
            asap: 54,
            old_group_address: 0x0240,
            new_group_address: 0x023f,
        };
        let plan = plan_new_links_with_replacement(
            &baseline,
            0x1132,
            &[replacement.new_link()],
            &BTreeSet::from([replacement.old_group_address]),
            &[],
            Some(replacement),
        )
        .unwrap();
        assert_eq!(
            plan.projected_tables.group_addresses,
            [0x023f, 0x0240, 0x0245]
        );
        let projected: Vec<_> = plan
            .projected_tables
            .associations
            .iter()
            .map(|row| (row.tsap, row.asap, row.group_address))
            .collect();
        assert_eq!(
            projected,
            [
                (3, 8, 0x0245),
                (2, 8, 0x0240),
                (2, 34, 0x0240),
                (1, 54, 0x023f),
                (3, 60, 0x0245),
            ]
        );
        assert!(
            plan_new_links(
                &baseline,
                0x1132,
                &[replacement.new_link()],
                &BTreeSet::new()
            )
            .is_err()
        );
    }

    #[test]
    fn replacement_rejects_ambiguous_old_missing_request_and_nonfresh_destination() {
        let baseline = snapshot();
        let replacement = Replacement {
            asap: 34,
            old_group_address: 0x0240,
            new_group_address: 0x0243,
        };
        let requested = replacement.new_link();
        for invalid in [
            Replacement {
                asap: 8,
                ..replacement
            },
            Replacement {
                asap: 55,
                ..replacement
            },
            Replacement {
                old_group_address: 0x0245,
                ..replacement
            },
            Replacement {
                new_group_address: 0x0245,
                ..replacement
            },
        ] {
            assert!(
                plan_new_links_with_replacement(
                    &baseline,
                    0x1132,
                    &[invalid.new_link()],
                    &BTreeSet::new(),
                    &[],
                    Some(invalid)
                )
                .is_err()
            );
        }
        for (links, reserved, allowed) in [
            (
                vec![NewLink {
                    asap: 55,
                    ..requested
                }],
                BTreeSet::new(),
                vec![],
            ),
            (
                vec![requested],
                BTreeSet::from([requested.group_address]),
                vec![],
            ),
            (vec![requested], BTreeSet::new(), vec![requested]),
        ] {
            assert!(
                plan_new_links_with_replacement(
                    &baseline,
                    0x1132,
                    &links,
                    &reserved,
                    &allowed,
                    Some(replacement)
                )
                .is_err()
            );
        }
    }

    #[test]
    fn rejects_a_plan_beyond_either_table_capacity() {
        let mut addresses = vec![u8::MAX, 0x11, 0x32];
        for address in 1..=254u16 {
            addresses.extend_from_slice(&address.to_be_bytes());
        }
        let group_limit = decode(&addresses, &[0]).unwrap();
        let new_link = NewLink {
            asap: 61,
            group_address: 0x0344,
        };
        let group_error =
            plan_new_links(&group_limit, 0x1132, &[new_link], &BTreeSet::new()).unwrap_err();
        assert!(group_error.to_string().contains("group addresses"));

        let mut associations = vec![u8::MAX];
        for asap in 0..u8::MAX {
            associations.extend_from_slice(&[1, asap]);
        }
        let association_limit = decode(&[2, 0x11, 0x32, 0x01, 0x00], &associations).unwrap();
        let association_error = plan_new_links(
            &association_limit,
            0x1132,
            &[NewLink {
                asap: u8::MAX,
                ..new_link
            }],
            &BTreeSet::new(),
        )
        .unwrap_err();
        assert!(association_error.to_string().contains("new associations"));
    }

    #[test]
    fn preserves_unrecognized_order_for_diagnostics_and_refuses_to_plan_it() {
        let tables = decode(&[2, 0x11, 0x32, 0, 1], &[2, 1, 5, 1, 4]).unwrap();
        assert_eq!(tables.associations[0].asap, 5);
        assert_eq!(tables.associations[1].asap, 4);
        let plan = plan_new_links(
            &tables,
            0x1132,
            &[NewLink {
                asap: 61,
                group_address: 0x02a4,
            }],
            &BTreeSet::new(),
        );
        assert!(plan.unwrap_err().to_string().contains("ASAP-grouped order"));
    }
}
