//! Release-only signer. Keys come from the release job's environment, never command arguments.
//!
//!   argus-update-signer <version> <file>...
//!       Writes <file>.sig for each file, the minisign signature
//!       (ARGUS_SIGNING_PRIVATE_KEY and its password), and <file>.pqsig, the
//!       ML-DSA-65 signature, when ARGUS_PQ_SIGNING_KEY is set. The file's name
//!       says what it is (argus_update_signature::Artifact::of_file_name).
//!   argus-update-signer pq-keygen <secret key file>
//!       Makes an ML-DSA-65 key: writes the secret key to a new file and prints
//!       the public key for resources/app.json (`updater.pqPubkeys`).
//!   argus-update-signer pq-public <secret key file>
//!       Prints the public key and key id of a secret key file.
use anyhow::{Context, Result};
use argus_update_signature::{Artifact, SecretKey};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fs, io::Cursor, path::Path};

fn signed(data: &[u8], key: &minisign::SecretKey, version: &str) -> Result<String> {
    semver::Version::parse(version)?;
    let comment = format!("version:{version}");
    let signature = minisign::sign(None, key, Cursor::new(data), Some(&comment), None)?;
    Ok(STANDARD.encode(signature.to_string()))
}

/// The post-quantum signature of a release file, by what its name says it is.
fn pq_signed(data: &[u8], key: &SecretKey, version: &str, path: &Path) -> Result<String> {
    semver::Version::parse(version)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("file name")?;
    let artifact = Artifact::of_file_name(name)
        .with_context(|| format!("{name}: not a release file with a post-quantum signature"))?;
    Ok(key.sign(artifact, version, data)?)
}

fn pq_key() -> Result<Option<SecretKey>> {
    match std::env::var("ARGUS_PQ_SIGNING_KEY") {
        Ok(text) if !text.trim().is_empty() => SecretKey::decode(&text)
            .map(Some)
            .context("invalid post-quantum signing key"),
        _ => Ok(None),
    }
}

fn sign_release(version: &str, files: &[String]) -> Result<()> {
    let encoded =
        std::env::var("ARGUS_SIGNING_PRIVATE_KEY").context("release signing key unavailable")?;
    let text = String::from_utf8(STANDARD.decode(encoded.trim())?)
        .context("invalid signing key encoding")?;
    let password = std::env::var("ARGUS_SIGNING_PRIVATE_KEY_PASSWORD").unwrap_or_default();
    let key = minisign::SecretKeyBox::from_string(&text)?.into_secret_key(Some(password))?;
    let pq_key = pq_key()?;
    for file in files {
        let data = fs::read(file).with_context(|| format!("reading {file}"))?;
        let signature = signed(&data, &key, version)?;
        // Both are made before either is written: a release file never has only one.
        let pq = pq_key
            .as_ref()
            .map(|key| pq_signed(&data, key, version, Path::new(file)).map(|s| (s, key.id())))
            .transpose()?;
        fs::write(format!("{file}.sig"), signature)?;
        if let Some((signature, id)) = pq {
            fs::write(format!("{file}.pqsig"), signature)?;
            println!("{file}: post-quantum signature by key {id}");
        }
    }
    Ok(())
}

fn pq_keygen(file: &str) -> Result<()> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("system random numbers: {e}"))?;
    let key = SecretKey::from_seed(seed);
    seed.fill(0);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .and_then(|mut out| std::io::Write::write_all(&mut out, key.encode().as_bytes()))
        .with_context(|| format!("writing {file}"))?;
    println!("secret key written to {file}; keep it offline, never in the repository");
    print_public(&key);
    Ok(())
}

fn print_public(key: &SecretKey) {
    println!("key id {}", key.id());
    println!("public key (resources/app.json, updater.pqPubkeys):");
    println!("{}", key.public_key());
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command, file] if command == "pq-keygen" => pq_keygen(file),
        [command, file] if command == "pq-public" => {
            let text = fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
            print_public(&SecretKey::decode(&text).context("not a post-quantum secret key")?);
            Ok(())
        }
        [version, files @ ..] if !files.is_empty() => sign_release(version, files),
        _ => anyhow::bail!(
            "usage: argus-update-signer VERSION FILE... | pq-keygen SECRET_FILE | pq-public SECRET_FILE"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn temporary_key_signatures_verify_and_bind_the_release_version() {
        let keys = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        let payload = b"native installer test payload";
        let encoded = signed(payload, &keys.sk, "1.2.3-beta.1").unwrap();
        let signature = minisign_verify::Signature::decode(
            &String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap(),
        )
        .unwrap();
        let key =
            minisign_verify::PublicKey::decode(&keys.pk.to_box().unwrap().to_string()).unwrap();
        key.verify(payload, &signature, false).unwrap();
        assert!(signature.trusted_comment().contains("version:1.2.3-beta.1"));
        assert!(key.verify(b"changed", &signature, false).is_err());
    }

    #[test]
    fn post_quantum_signatures_name_the_release_file() {
        use argus_update_signature::{Arch, PublicKey, verify};
        let key = SecretKey::from_seed([9; 32]);
        let trusted = [PublicKey::decode(&key.public_key()).unwrap()];
        let payload = b"native installer test payload";
        let installer = Path::new("bundle/Argus_1.2.3_arm64-setup.exe");
        let signature = pq_signed(payload, &key, "1.2.3", installer).unwrap();
        let arm64 = Artifact::Installer(Arch::Arm64);
        assert!(verify(&trusted, arm64, "1.2.3", payload, &signature).is_ok());
        let x64 = Artifact::Installer(Arch::X64);
        assert!(verify(&trusted, x64, "1.2.3", payload, &signature).is_err());
        for name in ["release-notes.json", "notes/release-notes.uk-UA.json"] {
            let notes = pq_signed(payload, &key, "1.2.3", Path::new(name)).unwrap();
            assert!(verify(&trusted, Artifact::ReleaseNotes, "1.2.3", payload, &notes).is_ok());
        }
        // Only files the updater reads get one, and only for a release version.
        assert!(pq_signed(payload, &key, "1.2.3", Path::new("Argus_1.2.3_x64.exe")).is_err());
        assert!(pq_signed(payload, &key, "latest", installer).is_err());
    }
}
