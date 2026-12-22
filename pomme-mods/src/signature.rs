use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use ed25519_dalek::{Signature, Signer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::discovery::ModSource;
use crate::keys::{KeyError, PublicKey, SecretKey, decode_hex, encode_hex};
use crate::trusted::TrustedKeys;

pub const SIGNATURE_FILE: &str = "signature.json";
const SCHEMA_VERSION: u32 = 1;
const ALGORITHM: &str = "ed25519";
const MESSAGE_PREFIX: &str = "pomme-mod-signature-v1\n";
const MAX_SIGNATURE_BYTES: u64 = 1 << 20;
const MAX_FILES: usize = 1 << 16;

/// The hex SHA-256 of every file of a package but the signature, by path
/// relative to the package root, with `/` separators.
pub type FileHashes = BTreeMap<String, String>;

#[derive(Debug, Error)]
pub enum PackageError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("unsafe file name {0:?}")]
    BadName(String),
    #[error("{0:?} appears twice")]
    Duplicate(String),
    #[error("{0:?} is a link")]
    Link(String),
    #[error("more than {MAX_FILES} files")]
    TooManyFiles,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SignatureDoc {
    schema_version: u32,
    algorithm: String,
    key_id: String,
    public_key: String,
    files: FileHashes,
    signature: String,
}

/// What reading a package's `signature.json` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verification {
    Unsigned,
    Untrusted {
        key_id: String,
    },
    Trusted {
        key_id: String,
        label: Option<String>,
    },
    Invalid(InvalidSignature),
}

impl Verification {
    #[must_use]
    pub fn key_id(&self) -> Option<&str> {
        match self {
            Self::Trusted { key_id, .. } | Self::Untrusted { key_id } => Some(key_id),
            Self::Unsigned | Self::Invalid(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum InvalidSignature {
    #[error("{SIGNATURE_FILE} is malformed: {0}")]
    Malformed(String),
    #[error("{SIGNATURE_FILE} is larger than {MAX_SIGNATURE_BYTES} bytes")]
    TooLarge,
    #[error("unsupported signature format")]
    Unsupported,
    #[error("the key id does not match the public key")]
    KeyIdMismatch,
    #[error("the signature does not match the file list")]
    BadSignature,
    #[error("{0:?} was changed after signing")]
    HashMismatch(String),
    #[error("{0:?} is signed but missing")]
    MissingFile(String),
    #[error("{0:?} was added after signing")]
    ExtraFile(String),
    #[error("the package cannot be read: {0}")]
    Unreadable(String),
}

fn message(files: &FileHashes) -> Vec<u8> {
    let mut message = MESSAGE_PREFIX.to_owned();
    for (path, hash) in files {
        message.push_str(&format!("{hash}  {path}\n"));
    }
    message.into_bytes()
}

fn checked_name(name: &str) -> Result<&str, PackageError> {
    let bad = name.is_empty()
        || name.starts_with('/')
        || name.contains('\\')
        || name.chars().any(char::is_control)
        || name.split('/').any(|part| matches!(part, "" | "." | ".."));
    if bad {
        Err(PackageError::BadName(name.to_owned()))
    } else {
        Ok(name)
    }
}

fn hash_reader(mut reader: impl Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(encode_hex(&hasher.finalize()))
}

/// The package-relative paths of the files under `dir`, sorted.
pub fn folder_files(dir: &Path) -> Result<Vec<String>, PackageError> {
    let mut files = Vec::new();
    collect_folder(dir, "", &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_folder(dir: &Path, prefix: &str, files: &mut Vec<String>) -> Result<(), PackageError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = format!("{prefix}{name}");
        checked_name(&relative)?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(PackageError::Link(relative));
        }
        if kind.is_dir() {
            collect_folder(&entry.path(), &format!("{relative}/"), files)?;
        } else {
            files.push(relative);
        }
        if files.len() > MAX_FILES {
            return Err(PackageError::TooManyFiles);
        }
    }
    Ok(())
}

/// Hashes every file of `source` except the root `signature.json`; a folder
/// and a zip of it give the same list.
pub fn hash_package(source: &ModSource) -> Result<FileHashes, PackageError> {
    let mut hashes = FileHashes::new();
    match source {
        ModSource::Folder(dir) => {
            for path in folder_files(dir)? {
                if path != SIGNATURE_FILE {
                    let hash = hash_reader(File::open(dir.join(&path))?)?;
                    hashes.insert(path, hash);
                }
            }
        }
        ModSource::Zip(zip) => {
            let mut archive = ZipArchive::new(File::open(zip)?)?;
            for index in 0..archive.len() {
                let mut entry = archive.by_index(index)?;
                if entry.is_dir() {
                    continue;
                }
                let name = checked_name(&entry.name()?)?.to_owned();
                if name == SIGNATURE_FILE {
                    continue;
                }
                if entry.is_symlink() {
                    return Err(PackageError::Link(name));
                }
                let hash = hash_reader(&mut entry)?;
                if hashes.insert(name.clone(), hash).is_some() {
                    return Err(PackageError::Duplicate(name));
                }
                if hashes.len() > MAX_FILES {
                    return Err(PackageError::TooManyFiles);
                }
            }
        }
    }
    Ok(hashes)
}

/// The contents of a `signature.json` over the package's current files.
pub fn sign_package(source: &ModSource, key: &SecretKey) -> Result<String, PackageError> {
    let files = hash_package(source)?;
    let public = key.public();
    let signature: Signature = key.0.sign(&message(&files));
    let doc = SignatureDoc {
        schema_version: SCHEMA_VERSION,
        algorithm: ALGORITHM.to_owned(),
        key_id: public.id(),
        public_key: public.to_hex(),
        files,
        signature: encode_hex(&signature.to_bytes()),
    };
    serde_json::to_string_pretty(&doc)
        .map(|json| json + "\n")
        .map_err(io::Error::from)
        .map_err(PackageError::from)
}

fn read_signature(source: &ModSource) -> Result<Option<Vec<u8>>, InvalidSignature> {
    let unreadable = |e: &dyn std::fmt::Display| InvalidSignature::Unreadable(e.to_string());
    let mut bytes = Vec::new();
    let found = match source {
        ModSource::Folder(dir) => match File::open(dir.join(SIGNATURE_FILE)) {
            Ok(file) => file
                .take(MAX_SIGNATURE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map(|_| true)
                .map_err(|e| unreadable(&e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(unreadable(&e)),
        },
        ModSource::Zip(zip) => {
            let mut archive = ZipArchive::new(File::open(zip).map_err(|e| unreadable(&e))?)
                .map_err(|e| unreadable(&e))?;
            match archive.by_name(SIGNATURE_FILE) {
                Ok(entry) => entry
                    .take(MAX_SIGNATURE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map(|_| true)
                    .map_err(|e| unreadable(&e))?,
                Err(zip::result::ZipError::FileNotFound) => false,
                Err(e) => return Err(unreadable(&e)),
            }
        }
    };
    if bytes.len() as u64 > MAX_SIGNATURE_BYTES {
        return Err(InvalidSignature::TooLarge);
    }
    Ok(found.then_some(bytes))
}

fn compare(signed: &FileHashes, actual: &FileHashes) -> Result<(), InvalidSignature> {
    for (path, hash) in signed {
        match actual.get(path) {
            None => return Err(InvalidSignature::MissingFile(path.clone())),
            Some(found) if found != hash => {
                return Err(InvalidSignature::HashMismatch(path.clone()));
            }
            Some(_) => {}
        }
    }
    match actual.keys().find(|path| !signed.contains_key(*path)) {
        Some(path) => Err(InvalidSignature::ExtraFile(path.clone())),
        None => Ok(()),
    }
}

fn check(source: &ModSource, bytes: &[u8]) -> Result<PublicKey, InvalidSignature> {
    let doc: SignatureDoc = serde_json::from_slice(bytes)
        .map_err(|error| InvalidSignature::Malformed(error.to_string()))?;
    if doc.schema_version != SCHEMA_VERSION || doc.algorithm != ALGORITHM {
        return Err(InvalidSignature::Unsupported);
    }
    let malformed = |error: KeyError| InvalidSignature::Malformed(error.to_string());
    let public = PublicKey::from_hex(&doc.public_key).map_err(malformed)?;
    if public.id() != doc.key_id {
        return Err(InvalidSignature::KeyIdMismatch);
    }
    let signature = decode_hex(&doc.signature)
        .map_err(malformed)
        .and_then(|bytes| {
            Signature::from_slice(&bytes)
                .map_err(|error| InvalidSignature::Malformed(error.to_string()))
        })?;
    public
        .0
        .verify_strict(&message(&doc.files), &signature)
        .map_err(|_| InvalidSignature::BadSignature)?;
    let actual =
        hash_package(source).map_err(|error| InvalidSignature::Unreadable(error.to_string()))?;
    compare(&doc.files, &actual)?;
    Ok(public)
}

/// Checks a package's `signature.json` against its files, then looks the key
/// up in `trusted`. The result grants nothing by itself.
#[must_use]
pub fn verify(source: &ModSource, trusted: &TrustedKeys) -> Verification {
    let bytes = match read_signature(source) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Verification::Unsigned,
        Err(invalid) => return Verification::Invalid(invalid),
    };
    match check(source, &bytes) {
        Err(invalid) => Verification::Invalid(invalid),
        Ok(public) => {
            let key_id = public.id();
            match trusted.get(&key_id) {
                Some(entry) if entry.public_key == public => Verification::Trusted {
                    key_id,
                    label: entry.label.clone(),
                },
                _ => Verification::Untrusted { key_id },
            }
        }
    }
}

/// The key a package's signature names, when the signature itself checks out.
#[cfg(feature = "host")]
#[must_use]
pub fn signer(source: &ModSource) -> Option<PublicKey> {
    let bytes = read_signature(source).ok()??;
    check(source, &bytes).ok()
}

/// Writes the files of `dir` as a zip, in path order.
pub fn write_zip(dir: &Path, out: &Path) -> Result<(), PackageError> {
    let mut zip = ZipWriter::new(File::create(out)?);
    for path in folder_files(dir)? {
        zip.start_file(&path, SimpleFileOptions::default())?;
        io::copy(&mut File::open(dir.join(&path))?, &mut zip)?;
    }
    zip.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    const SEED: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    const OTHER_SEED: &str = "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb";

    struct Package {
        dir: TempDir,
    }

    impl Package {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let root = dir.path().join("pkg");
            fs::create_dir_all(root.join("assets/demo")).unwrap();
            fs::write(root.join("pomme.mod.json"), "{}").unwrap();
            fs::write(root.join("mod.wasm"), b"\0asm").unwrap();
            fs::write(root.join("assets/demo/a.txt"), "a").unwrap();
            Self { dir }
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("pkg")
        }

        fn folder(&self) -> ModSource {
            ModSource::Folder(self.root())
        }

        fn zip(&self) -> ModSource {
            let out = self.dir.path().join("pkg.zip");
            write_zip(&self.root(), &out).unwrap();
            ModSource::Zip(out)
        }

        fn sign(&self, seed: &str) {
            let key = SecretKey::from_hex(seed).unwrap();
            let json = sign_package(&self.folder(), &key).unwrap();
            fs::write(self.root().join(SIGNATURE_FILE), json).unwrap();
        }
    }

    fn trusting(seed: &str, label: Option<&str>) -> TrustedKeys {
        let public = SecretKey::from_hex(seed).unwrap().public();
        let label = label.map_or(String::new(), |label| format!(r#","label":"{label}""#));
        TrustedKeys::parse(&format!(
            r#"{{"keys":{{"{}":{{"publicKey":"{}"{label}}}}}}}"#,
            public.id(),
            public.to_hex()
        ))
        .unwrap()
    }

    #[test]
    fn unsigned_without_a_signature_file() {
        let package = Package::new();
        let none = TrustedKeys::default();
        assert_eq!(verify(&package.folder(), &none), Verification::Unsigned);
        assert_eq!(verify(&package.zip(), &none), Verification::Unsigned);
    }

    #[test]
    fn signed_by_a_trusted_or_unknown_key() {
        let package = Package::new();
        package.sign(SEED);
        let id = SecretKey::from_hex(SEED).unwrap().public().id();
        let trusted = trusting(SEED, Some("Alice"));
        for source in [package.folder(), package.zip()] {
            assert_eq!(
                verify(&source, &trusted),
                Verification::Trusted {
                    key_id: id.clone(),
                    label: Some("Alice".to_owned())
                }
            );
            assert_eq!(
                verify(&source, &TrustedKeys::default()),
                Verification::Untrusted { key_id: id.clone() }
            );
            assert_eq!(
                verify(&source, &trusting(OTHER_SEED, None)),
                Verification::Untrusted { key_id: id.clone() }
            );
        }
    }

    #[test]
    fn folder_and_zip_hash_the_same() {
        let package = Package::new();
        package.sign(SEED);
        assert_eq!(
            hash_package(&package.folder()).unwrap(),
            hash_package(&package.zip()).unwrap()
        );
        assert!(
            !hash_package(&package.folder())
                .unwrap()
                .contains_key(SIGNATURE_FILE)
        );
    }

    #[test]
    fn signing_is_deterministic() {
        let package = Package::new();
        let key = SecretKey::from_hex(SEED).unwrap();
        assert_eq!(
            sign_package(&package.folder(), &key).unwrap(),
            sign_package(&package.folder(), &key).unwrap()
        );
    }

    fn invalid(source: &ModSource) -> InvalidSignature {
        match verify(source, &TrustedKeys::default()) {
            Verification::Invalid(invalid) => invalid,
            other => panic!("expected invalid, got {other:?}"),
        }
    }

    #[test]
    fn a_changed_file_is_invalid() {
        let package = Package::new();
        package.sign(SEED);
        fs::write(package.root().join("mod.wasm"), b"\0asm evil").unwrap();
        let expected = InvalidSignature::HashMismatch("mod.wasm".to_owned());
        assert_eq!(invalid(&package.folder()), expected);
        assert_eq!(invalid(&package.zip()), expected);
    }

    #[test]
    fn an_added_file_is_invalid() {
        let package = Package::new();
        package.sign(SEED);
        fs::write(package.root().join("assets/demo/b.txt"), "b").unwrap();
        let expected = InvalidSignature::ExtraFile("assets/demo/b.txt".to_owned());
        assert_eq!(invalid(&package.folder()), expected);
        assert_eq!(invalid(&package.zip()), expected);
    }

    #[test]
    fn a_removed_file_is_invalid() {
        let package = Package::new();
        package.sign(SEED);
        fs::remove_file(package.root().join("assets/demo/a.txt")).unwrap();
        let expected = InvalidSignature::MissingFile("assets/demo/a.txt".to_owned());
        assert_eq!(invalid(&package.folder()), expected);
        assert_eq!(invalid(&package.zip()), expected);
    }

    #[test]
    fn a_swapped_key_is_invalid() {
        let package = Package::new();
        package.sign(SEED);
        let path = package.root().join(SIGNATURE_FILE);
        let other = SecretKey::from_hex(OTHER_SEED).unwrap().public();
        let json = fs::read_to_string(&path).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
        let swap = |key_id: String, public_key: String| {
            let mut doc = doc.clone();
            doc["keyId"] = key_id.into();
            doc["publicKey"] = public_key.into();
            fs::write(&path, doc.to_string()).unwrap();
            invalid(&package.folder())
        };
        assert_eq!(
            swap(other.id(), other.to_hex()),
            InvalidSignature::BadSignature
        );
        assert_eq!(
            swap("00".repeat(16), other.to_hex()),
            InvalidSignature::KeyIdMismatch
        );
    }

    #[test]
    fn a_tampered_hash_list_is_invalid() {
        let package = Package::new();
        package.sign(SEED);
        let path = package.root().join(SIGNATURE_FILE);
        let mut doc: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        doc["files"]["mod.wasm"] = "00".repeat(32).into();
        fs::write(&path, doc.to_string()).unwrap();
        assert_eq!(invalid(&package.folder()), InvalidSignature::BadSignature);
    }

    #[test]
    fn a_malformed_signature_file_is_invalid() {
        let package = Package::new();
        fs::write(package.root().join(SIGNATURE_FILE), "not json").unwrap();
        assert!(matches!(
            invalid(&package.folder()),
            InvalidSignature::Malformed(_)
        ));
        fs::write(
            package.root().join(SIGNATURE_FILE),
            r#"{"schemaVersion":2,"algorithm":"ed25519","keyId":"","publicKey":"","files":{},"signature":""}"#,
        )
        .unwrap();
        assert_eq!(invalid(&package.folder()), InvalidSignature::Unsupported);
    }

    #[test]
    fn unsafe_names_cannot_be_signed() {
        for name in ["../x", "/x", "a//b", "a\\b", "./a", "a\nb", ""] {
            assert!(checked_name(name).is_err(), "{name:?}");
        }
        assert!(checked_name("assets/demo/a.txt").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_be_signed() {
        let package = Package::new();
        std::os::unix::fs::symlink("/etc/hostname", package.root().join("link")).unwrap();
        assert!(matches!(
            hash_package(&package.folder()),
            Err(PackageError::Link(_))
        ));
    }

    #[test]
    fn write_zip_round_trips_the_file_list() {
        let package = Package::new();
        let ModSource::Zip(path) = package.zip() else {
            unreachable!()
        };
        let mut archive = ZipArchive::new(File::open(path).unwrap()).unwrap();
        let mut names: Vec<_> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["assets/demo/a.txt", "mod.wasm", "pomme.mod.json"]);
        let mut text = String::new();
        archive
            .by_name("assets/demo/a.txt")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "a");
    }
}
