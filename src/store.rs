use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::Path,
};

use anyhow::{Context, Result};
use tempfile::NamedTempFile;

use crate::project::{Project, ProjectError};

/// Serializes edits from cooperating processes and replaces the YAML atomically.
pub fn edit_project(
    path: &Path,
    edit: impl FnOnce(&mut Project) -> Result<(), ProjectError>,
) -> Result<Project> {
    let path = fs::canonicalize(path)
        .with_context(|| format!("Projektpfad {} auflösen", path.display()))?;
    let directory = path.parent().context("Projektverzeichnis fehlt")?;
    let mut lock_name = path
        .file_name()
        .context("Projektdateiname fehlt")?
        .to_os_string();
    lock_name.push(".knx.lock");
    let lock_path = directory.join(lock_name);

    // Keep the lock file in place so waiting processes retain the same lock.
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("Projektsperre {} öffnen", lock_path.display()))?;
    lock.lock()
        .with_context(|| format!("Projekt {} sperren", path.display()))?;

    if !fs::symlink_metadata(&path)?.is_file() {
        anyhow::bail!("{} ist keine reguläre Projektdatei", path.display());
    }
    let original = fs::read_to_string(&path)
        .with_context(|| format!("Projekt {} als UTF-8 lesen", path.display()))?;
    let mut project = Project::from_yaml(&original, &path)?;
    let before = serde_yaml_ng::to_string(&project).context("Projektzustand erfassen")?;
    edit(&mut project)?;
    project.validate()?;
    let updated = serde_yaml_ng::to_string(&project).context("Projekt als YAML schreiben")?;

    if updated == before {
        ensure_unchanged(&path, original.as_bytes())?;
        return Ok(project);
    }

    let mut replacement = NamedTempFile::new_in(directory)
        .with_context(|| format!("Temporäre Projektdatei in {} anlegen", directory.display()))?;
    replacement
        .write_all(updated.as_bytes())
        .context("Temporäre Projektdatei schreiben")?;
    let permissions = fs::metadata(&path)
        .with_context(|| format!("Dateirechte von {} lesen", path.display()))?
        .permissions();
    replacement
        .as_file()
        .set_permissions(permissions)
        .context("Dateirechte auf die temporäre Projektdatei übertragen")?;
    replacement
        .as_file()
        .sync_all()
        .context("Temporäre Projektdatei synchronisieren")?;

    ensure_unchanged(&path, original.as_bytes())?;
    replacement
        .persist(&path)
        .map_err(|failure| failure.error)
        .with_context(|| format!("Projektdatei {} ersetzen", path.display()))?;
    Ok(project)
}

fn ensure_unchanged(path: &Path, original: &[u8]) -> Result<()> {
    if !fs::symlink_metadata(path)?.is_file()
        || fs::read(path).with_context(|| format!("Projekt {} erneut lesen", path.display()))?
            != original
    {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            format!(
                "Projekt {} wurde während der Bearbeitung extern geändert",
                path.display()
            ),
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::PathBuf, sync::Barrier, thread};
    use tempfile::TempDir;

    const ORIGINAL: &str = "# Projektkommentar\r\nschema_version: 1\r\nname: Prüfanlage\r\n";
    const EXTERNAL: &str = "schema_version: 1\nname: Externe Änderung\n";

    fn fixture() -> Result<(TempDir, PathBuf)> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("projekt.yaml");
        fs::write(&path, ORIGINAL)?;
        Ok((directory, path))
    }

    #[test]
    fn unchanged_project_preserves_source_bytes() -> Result<()> {
        let (_directory, path) = fixture()?;
        let project = edit_project(&path, |_| Ok(()))?;
        assert_eq!(project.name, "Prüfanlage");
        assert_eq!(fs::read_to_string(path)?, ORIGINAL);
        Ok(())
    }

    #[test]
    fn invalid_project_is_not_written() -> Result<()> {
        let (_directory, path) = fixture()?;
        assert!(
            edit_project(&path, |project| {
                project.name.clear();
                Ok(())
            })
            .is_err()
        );
        assert_eq!(fs::read_to_string(path)?, ORIGINAL);
        Ok(())
    }

    #[test]
    fn manual_change_is_not_overwritten() -> Result<()> {
        let (directory, path) = fixture()?;
        let error = edit_project(&path, |project| {
            fs::write(&path, EXTERNAL).unwrap();
            project.name = "Bearbeitung im Manager".into();
            Ok(())
        })
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(io::ErrorKind::Interrupted)
        );
        assert_eq!(fs::read_to_string(&path)?, EXTERNAL);
        assert_eq!(fs::read_dir(directory.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn concurrent_edits_do_not_overwrite_each_other() -> Result<()> {
        let (_directory, path) = fixture()?;
        let start = Barrier::new(4);
        thread::scope(|workers| {
            for _ in 0..4 {
                workers.spawn(|| {
                    start.wait();
                    edit_project(&path, |project| {
                        project.name.push('!');
                        Ok(())
                    })
                    .unwrap();
                });
            }
        });
        assert_eq!(Project::load(&path)?.name, "Prüfanlage!!!!");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn successful_edit_keeps_permissions() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let (_directory, path) = fixture()?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
        edit_project(&path, |project| {
            project.name = "Aktualisiert".into();
            Ok(())
        })?;
        assert_eq!(Project::load(&path)?.name, "Aktualisiert");
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o640);
        Ok(())
    }
}
