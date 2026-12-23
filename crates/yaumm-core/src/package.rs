//! Recognises and opens downloaded packages.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

use crate::tr;

/// Every disk image ends with a block of this size that starts with "koly".
const IMAGE_TRAILER: i64 = 512;
const MAX_DEPTH: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFormat {
    DiskImage,
    Installer,
    Zip,
    TarGzip,
    TarXz,
    TarBzip2,
}

impl PackageFormat {
    pub const ALL: [Self; 6] = [
        Self::DiskImage,
        Self::Installer,
        Self::Zip,
        Self::TarGzip,
        Self::TarXz,
        Self::TarBzip2,
    ];

    pub const fn extension(self) -> &'static str {
        match self {
            Self::DiskImage => "dmg",
            Self::Installer => "pkg",
            Self::Zip => "zip",
            Self::TarGzip => "tar.gz",
            Self::TarXz => "tar.xz",
            Self::TarBzip2 => "tar.bz2",
        }
    }

    /// Looks at the content, since addresses often end in `download.php`.
    pub fn detect(path: &Path) -> io::Result<Option<Self>> {
        let mut file = File::open(path)?;
        if file.metadata()?.len() >= IMAGE_TRAILER.unsigned_abs() {
            let mut trailer = [0; 4];
            file.seek(SeekFrom::End(-IMAGE_TRAILER))?;
            file.read_exact(&mut trailer)?;
            if &trailer == b"koly" {
                return Ok(Some(Self::DiskImage));
            }
            file.rewind()?;
        }
        let mut start = Vec::new();
        file.take(6).read_to_end(&mut start)?;
        let signatures: [(&[u8], Self); 5] = [
            (b"xar!", Self::Installer),
            (b"PK\x03\x04", Self::Zip),
            (b"\x1f\x8b", Self::TarGzip),
            (b"\xfd7zXZ\0", Self::TarXz),
            (b"BZh", Self::TarBzip2),
        ];
        Ok(signatures
            .into_iter()
            .find(|(signature, _)| start.starts_with(signature))
            .map(|(_, format)| format))
    }
}

/// The content of a package. It disappears when this value is dropped.
#[derive(Debug)]
pub struct OpenedPackage {
    folder: TempDir,
    is_mounted: bool,
}

impl OpenedPackage {
    /// Makes the content readable without running anything from it.
    pub fn open(file: &Path, format: PackageFormat) -> io::Result<Self> {
        let folder = TempDir::with_prefix("yaumm-")?;
        let is_mounted = format == PackageFormat::DiskImage;
        let mut command = match format {
            PackageFormat::DiskImage => {
                let mut command = Command::new("/usr/bin/hdiutil");
                command
                    .args(["attach", "-readonly", "-nobrowse", "-noautoopen", "-quiet"])
                    .arg("-mountpoint")
                    .arg(folder.path())
                    .arg(file);
                command
            }
            PackageFormat::Zip => {
                let mut command = Command::new("/usr/bin/ditto");
                command.args(["-x", "-k"]).arg(file).arg(folder.path());
                command
            }
            PackageFormat::TarGzip | PackageFormat::TarXz | PackageFormat::TarBzip2 => {
                let mut command = Command::new("/usr/bin/tar");
                command.arg("-xf").arg(file).arg("-C").arg(folder.path());
                command
            }
            PackageFormat::Installer => {
                return Err(io::Error::from(io::ErrorKind::Unsupported));
            }
        };
        run_silently(&mut command)?;
        Ok(Self { folder, is_mounted })
    }

    /// Finds entries with this extension, but not inside of other bundles.
    pub fn find_by_extension(&self, extension: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        walk(self.folder.path(), MAX_DEPTH, &mut |path| {
            if path.extension().is_some_and(|own| own == extension) {
                found.push(path.to_owned());
            }
            !is_bundle(path)
        });
        found
    }
}

impl Drop for OpenedPackage {
    fn drop(&mut self) {
        if self.is_mounted {
            // An image that stays mounted is a nuisance, but not an error.
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force", "-quiet"])
                .arg(self.folder.path())
                .output();
        }
    }
}

/// Without input a disk image that asks for a licence fails to open. Agreeing
/// is up to the user, so nothing is answered here.
fn run_silently(command: &mut Command) -> io::Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(tr!(
            "The package cannot be opened",
            "Das Paket lässt sich nicht öffnen"
        )))
    }
}

/// Whether a disk image shows a licence text before it opens.
pub fn asks_for_license(image: &Path) -> bool {
    Command::new("/usr/bin/hdiutil")
        .arg("imageinfo")
        .arg(image)
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .any(|line| line.trim() == "Software License Agreement: true")
        })
}

fn is_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        ["app", "pkg", "jdk", "framework"]
            .iter()
            .any(|b| extension == *b)
    })
}

/// Visits files and folders without following links. Disk images usually
/// contain a link to `/Applications`.
fn walk(folder: &Path, depth: usize, visit: &mut impl FnMut(&Path) -> bool) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_symlink() && visit(&path) && kind.is_dir() && depth > 1 {
            walk(&path, depth - 1, visit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_recognised_by_content() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("download.php");
        let mut image = vec![0; 2048];
        image[1536..1540].copy_from_slice(b"koly");
        let cases: [(&[u8], Option<PackageFormat>); 6] = [
            (b"xar!....", Some(PackageFormat::Installer)),
            (b"PK\x03\x04....", Some(PackageFormat::Zip)),
            (b"\x1f\x8b\x08", Some(PackageFormat::TarGzip)),
            (&image, Some(PackageFormat::DiskImage)),
            (b"<!DOCTYPE html><html>", None),
            (b"", None),
        ];
        for (content, expected) in cases {
            fs::write(&file, content).unwrap();
            assert_eq!(PackageFormat::detect(&file).unwrap(), expected);
        }
    }

    #[test]
    fn archives_are_opened_and_cleaned_up() {
        let folder = TempDir::new().unwrap();
        let app = folder.path().join("in/Demo.app/Contents/Helper.app");
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("file"), "x").unwrap();
        std::os::unix::fs::symlink("/Applications", folder.path().join("in/Applications")).unwrap();
        let archive = folder.path().join("demo.tar.gz");
        let status = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(folder.path().join("in"))
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());

        let opened = OpenedPackage::open(&archive, PackageFormat::TarGzip).unwrap();
        let content = opened.folder.path().to_owned();
        assert_eq!(
            opened.find_by_extension("app"),
            [content.join("Demo.app")],
            "nested apps and links are skipped"
        );
        drop(opened);
        assert!(!content.exists());
    }

    #[test]
    fn damaged_archives_are_reported() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("a.zip");
        fs::write(&file, b"PK\x03\x04broken").unwrap();
        assert!(OpenedPackage::open(&file, PackageFormat::Zip).is_err());
    }
}
