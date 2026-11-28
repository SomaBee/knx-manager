//! Password-based decoding of AES-256 project entries in ETS6 exports.

use std::io::{Read, Seek};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use zeroize::Zeroizing;
use zip::{AesMode, HasZipMetadata, ZipArchive, result::ZipError};

const PROJECT_SALT: &[u8] = b"21.project.ets.knx.org";
const PROJECT_ROUNDS: u32 = 65_536;
const MAX_PASSWORD_BYTES: usize = 4096;

pub(crate) struct Ets6Password(Zeroizing<[u8; 44]>);

impl Ets6Password {
    pub(crate) fn new(project_password: &str) -> Result<Self> {
        ensure!(
            !project_password.is_empty(),
            "The protected ETS6 archive requires its project password"
        );
        ensure!(
            project_password.len() <= MAX_PASSWORD_BYTES,
            "The ETS6 project password exceeds the input length limit"
        );

        // KNX Project Schema 23, section 4.2.4, uses UTF-16LE without a BOM.
        let mut utf16_le = Zeroizing::new(Vec::with_capacity(project_password.len() * 2));
        for unit in project_password.encode_utf16() {
            utf16_le.extend(unit.to_le_bytes());
        }
        let mut key = Zeroizing::new([0; 32]);
        pbkdf2_hmac::<Sha256>(&utf16_le, PROJECT_SALT, PROJECT_ROUNDS, key.as_mut_slice());
        let mut encoded = Zeroizing::new([0; 44]);
        STANDARD
            .encode_slice(key.as_slice(), encoded.as_mut_slice())
            .context("Encode the ETS6 archive password")?;
        Ok(Self(encoded))
    }

    pub(crate) fn read_entry(
        &self,
        archive: &mut ZipArchive<impl Read + Seek>,
        index: usize,
        limit: u64,
    ) -> Result<Vec<u8>> {
        let read_limit = limit
            .checked_add(1)
            .context("Invalid ETS6 project entry size limit")?;
        let entry = archive
            .by_index_data(index)
            .context("Read protected ETS6 archive directory")?;
        let expected_size = entry.size();
        ensure!(
            expected_size <= limit,
            "ETS6 project entry exceeds the size limit"
        );
        ensure!(
            entry.encrypted()
                && matches!(
                    entry.get_metadata().aes_settings(),
                    Some((AesMode::Aes256, _))
                ),
            "Protected ETS6 project entry must use AES-256"
        );

        let file = match archive.by_index_decrypt(index, &*self.0) {
            Ok(file) => file,
            Err(ZipError::InvalidPassword) => {
                bail!("The ETS6 project password is incorrect, or the protected archive is damaged")
            }
            Err(_) => bail!("Unable to open the protected ETS6 project entry"),
        };
        let mut plaintext = Zeroizing::new(Vec::new());
        // ZIP authenticates only at EOF. Keep plaintext private until the
        // entire bounded entry has been read successfully.
        file.take(read_limit)
            .read_to_end(&mut plaintext)
            .map_err(|_| {
                anyhow::anyhow!("Unable to read or authenticate the protected ETS6 project entry")
            })?;
        ensure!(
            plaintext.len() as u64 <= limit,
            "ETS6 project entry exceeds the size limit"
        );
        ensure!(
            plaintext.len() as u64 == expected_size,
            "ETS6 project entry size does not match the archive directory"
        );
        Ok(std::mem::take(&mut *plaintext))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::{AesSalt, CompressionMethod, ZipWriter, write::SimpleFileOptions};

    use super::*;

    const XML: &[u8] = b"<KNX><Project Id=\"P-0001\"/></KNX>";
    const ZIP_PASSWORD: &[u8; 44] = b"2+IIP7ErCPPKxFjJXc59GFx2+w/1VTLHjJ2duc04CYQ=";

    fn archive_bytes(encrypted: bool) -> Vec<u8> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let options = if encrypted {
            // A single-entry test archive with an explicit fixture salt.
            options.with_aes_encryption_and_salt(ZIP_PASSWORD, AesSalt::Aes256([0x14; 16]))
        } else {
            options
        };
        archive.start_file("project.xml", options).unwrap();
        archive.write_all(XML).unwrap();
        archive.finish().unwrap().into_inner()
    }

    #[test]
    fn derives_standard_base64_from_utf16le_passwords() {
        assert_eq!(&*Ets6Password::new("test").unwrap().0, ZIP_PASSWORD);
        assert_eq!(
            &*Ets6Password::new("Knx¥🪴").unwrap().0,
            b"1Nzy9Zpc8zW2QqdNK4ZWjPE97WuOOo6pRUTBw7cuThE="
        );
        assert!(Ets6Password::new("").is_err());
    }

    #[test]
    fn decodes_only_bounded_aes_entries_with_the_supplied_password() {
        let mut archive = ZipArchive::new(Cursor::new(archive_bytes(true))).unwrap();
        let wrong_password = Ets6Password::new("incorrect fixture password").unwrap();
        let error = wrong_password
            .read_entry(&mut archive, 0, XML.len() as u64)
            .unwrap_err();
        assert!(error.to_string().contains("password is incorrect"));
        assert!(!error.to_string().contains("incorrect fixture password"));

        let password = Ets6Password::new("test").unwrap();
        assert!(
            password
                .read_entry(&mut archive, 0, XML.len() as u64 - 1)
                .unwrap_err()
                .to_string()
                .contains("size limit")
        );
        assert_eq!(
            password
                .read_entry(&mut archive, 0, XML.len() as u64)
                .unwrap(),
            XML
        );

        let mut plaintext = ZipArchive::new(Cursor::new(archive_bytes(false))).unwrap();
        assert!(
            password
                .read_entry(&mut plaintext, 0, XML.len() as u64)
                .unwrap_err()
                .to_string()
                .contains("AES-256")
        );
    }

    #[test]
    fn rejects_tampered_authentication_before_returning_xml() {
        let mut bytes = archive_bytes(true);
        let last_byte = {
            let mut archive = ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let entry = archive.by_index_raw(0).unwrap();
            (entry.data_start().unwrap() + entry.compressed_size() - 1) as usize
        };
        bytes[last_byte] ^= 0x01;
        let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert!(
            Ets6Password::new("test")
                .unwrap()
                .read_entry(&mut archive, 0, XML.len() as u64)
                .unwrap_err()
                .to_string()
                .contains("authenticate")
        );
    }
}
