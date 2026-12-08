//! Hybrid post-quantum signatures for Bridge update packages.
//!
//! The Tauri updater verifies a classical minisign (Ed25519) signature over every update. That
//! format belongs to Tauri, so Bridge adds a second, independent signature next to it and checks
//! both before installing:
//!
//! * **Ed25519** (RFC 8032, strict verification): protects against everything Ed25519 protects
//!   against today.
//! * **ML-DSA-65** (FIPS 204, category 3): protects against a future quantum computer that can
//!   forge Ed25519.
//!
//! A package is accepted only if **both** signatures verify (AND composition), so the result is at
//! least as strong as the stronger of the two: a break of ML-DSA alone, or of Ed25519 alone, does
//! not let an attacker forge an update.
//!
//! What is signed is a short, domain-separated statement, not the raw package, so one signature
//! cannot be replayed for another version or platform:
//!
//! ```text
//! BRIDGE-PQ-UPDATE-V1\n
//! version=<x.y.z>\n
//! target=<platform key in latest.json, e.g. linux-x86_64>\n
//! sha256=<lowercase hex of the exact bytes the updater downloaded>\n
//! ```
//!
//! Text encodings (all standard base64 after the prefix; the version is in the prefix so a future
//! `v2` can coexist with `v1`):
//!
//! | what       | prefix                | payload                                      |
//! |------------|-----------------------|----------------------------------------------|
//! | public key | `bridge-pq-pub-v1:`   | Ed25519 pk (32) ‖ ML-DSA-65 pk (1952)        |
//! | secret key | `bridge-pq-sec-v1:`   | Ed25519 seed (32) ‖ ML-DSA seed (32)         |
//! | signature  | `bridge-pq-sig-v1:`   | Ed25519 sig (64) ‖ ML-DSA-65 sig (3309)      |
//!
//! Library status: `ed25519-dalek` is widely reviewed. RustCrypto's `ml-dsa` states that it has not
//! been independently audited; that is acceptable here only because of the AND composition above.

use base64::Engine as _;
use ed25519_dalek::{Signer as _, SigningKey as EdSecret, VerifyingKey as EdPublic};
use ml_dsa::{
    EncodedSignature, EncodedVerifyingKey, Keypair as _, MlDsa65, Seed, SigningKey as PqSecret,
    VerifyingKey as PqPublic,
};
use sha2::{Digest, Sha256};
use std::fmt;

pub const PUBLIC_PREFIX: &str = "bridge-pq-pub-v1:";
pub const SECRET_PREFIX: &str = "bridge-pq-sec-v1:";
pub const SIGNATURE_PREFIX: &str = "bridge-pq-sig-v1:";
/// ML-DSA application context string (FIPS 204 `ctx`), also a domain separator.
const CONTEXT: &[u8] = b"bridge-update-v1";

const ED_PUBLIC: usize = 32;
const ED_SIGNATURE: usize = 64;
const PQ_PUBLIC: usize = 1952;
const PQ_SIGNATURE: usize = 3309;

/// Why a key or signature was refused. Deliberately coarse: callers show it to users.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// A key or signature string is malformed (prefix, base64, or length).
    Malformed(&'static str),
    /// A field of the signed statement is not allowed (for example a newline in the target).
    Statement,
    /// The signature does not verify for this public key and statement.
    Invalid,
    /// The operating system could not provide randomness.
    Random,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed(what) => write!(f, "malformed {what}"),
            Error::Statement => f.write_str("invalid version or target"),
            Error::Invalid => f.write_str("post-quantum signature does not verify"),
            Error::Random => f.write_str("no system randomness available"),
        }
    }
}

impl std::error::Error for Error {}

pub struct PublicKey {
    ed: EdPublic,
    pq: PqPublic<MlDsa65>,
}

pub struct SecretKey {
    ed: EdSecret,
    pq: PqSecret<MlDsa65>,
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn unwrap_prefix(text: &str, prefix: &str, what: &'static str) -> Result<Vec<u8>, Error> {
    let body = text
        .trim()
        .strip_prefix(prefix)
        .ok_or(Error::Malformed(what))?;
    b64().decode(body).map_err(|_| Error::Malformed(what))
}

/// The exact bytes both algorithms sign. Fields may not contain control characters, which keeps the
/// statement unambiguous (no field can smuggle in a line break and forge another field).
pub fn statement(version: &str, target: &str, sha256: &[u8; 32]) -> Result<Vec<u8>, Error> {
    let clean = |s: &str| {
        !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_graphic() && c != '=')
    };
    if !clean(version) || !clean(target) {
        return Err(Error::Statement);
    }
    Ok(format!(
        "BRIDGE-PQ-UPDATE-V1\nversion={version}\ntarget={target}\nsha256={}\n",
        hex::encode(sha256)
    )
    .into_bytes())
}

impl PublicKey {
    pub fn decode(text: &str) -> Result<Self, Error> {
        let bytes = unwrap_prefix(text, PUBLIC_PREFIX, "public key")?;
        if bytes.len() != ED_PUBLIC + PQ_PUBLIC {
            return Err(Error::Malformed("public key"));
        }
        let ed_bytes: [u8; ED_PUBLIC] = bytes[..ED_PUBLIC].try_into().expect("length checked");
        let ed = EdPublic::from_bytes(&ed_bytes).map_err(|_| Error::Malformed("public key"))?;
        let encoded = EncodedVerifyingKey::<MlDsa65>::try_from(&bytes[ED_PUBLIC..])
            .map_err(|_| Error::Malformed("public key"))?;
        Ok(Self {
            ed,
            pq: PqPublic::decode(&encoded),
        })
    }

    pub fn encode(&self) -> String {
        let mut bytes = self.ed.to_bytes().to_vec();
        bytes.extend_from_slice(&self.pq.encode());
        format!("{PUBLIC_PREFIX}{}", b64().encode(bytes))
    }

    /// Checks `signature` over the statement for `version`, `target` and the bytes of `artifact`.
    /// Both algorithms must verify.
    pub fn verify(
        &self,
        version: &str,
        target: &str,
        artifact: &[u8],
        signature: &str,
    ) -> Result<(), Error> {
        let digest: [u8; 32] = Sha256::digest(artifact).into();
        self.verify_digest(version, target, &digest, signature)
    }

    pub fn verify_digest(
        &self,
        version: &str,
        target: &str,
        sha256: &[u8; 32],
        signature: &str,
    ) -> Result<(), Error> {
        let bytes = unwrap_prefix(signature, SIGNATURE_PREFIX, "signature")?;
        if bytes.len() != ED_SIGNATURE + PQ_SIGNATURE {
            return Err(Error::Malformed("signature"));
        }
        let message = statement(version, target, sha256)?;
        let ed_sig = ed25519_dalek::Signature::from_slice(&bytes[..ED_SIGNATURE])
            .map_err(|_| Error::Malformed("signature"))?;
        let pq_encoded = EncodedSignature::<MlDsa65>::try_from(&bytes[ED_SIGNATURE..])
            .map_err(|_| Error::Malformed("signature"))?;
        let pq_sig = ml_dsa::Signature::<MlDsa65>::decode(&pq_encoded)
            .ok_or(Error::Malformed("signature"))?;
        // Evaluate both before deciding, so timing does not reveal which half failed.
        let ed_ok = self.ed.verify_strict(&message, &ed_sig).is_ok();
        let pq_ok = self.pq.verify_with_context(&message, CONTEXT, &pq_sig);
        if ed_ok & pq_ok {
            Ok(())
        } else {
            Err(Error::Invalid)
        }
    }
}

impl SecretKey {
    pub fn generate() -> Result<Self, Error> {
        let mut seeds = [0u8; 64];
        getrandom::fill(&mut seeds).map_err(|_| Error::Random)?;
        Ok(Self::from_seeds(
            seeds[..32].try_into().expect("32 bytes"),
            seeds[32..].try_into().expect("32 bytes"),
        ))
    }

    fn from_seeds(ed: [u8; 32], pq: [u8; 32]) -> Self {
        Self {
            ed: EdSecret::from_bytes(&ed),
            pq: PqSecret::<MlDsa65>::from_seed(&Seed::from(pq)),
        }
    }

    pub fn decode(text: &str) -> Result<Self, Error> {
        let bytes = unwrap_prefix(text, SECRET_PREFIX, "secret key")?;
        if bytes.len() != 64 {
            return Err(Error::Malformed("secret key"));
        }
        Ok(Self::from_seeds(
            bytes[..32].try_into().expect("length checked"),
            bytes[32..].try_into().expect("length checked"),
        ))
    }

    pub fn encode(&self) -> String {
        let mut bytes = self.ed.to_bytes().to_vec();
        bytes.extend_from_slice(&self.pq.to_seed());
        format!("{SECRET_PREFIX}{}", b64().encode(bytes))
    }

    pub fn public(&self) -> PublicKey {
        PublicKey {
            ed: self.ed.verifying_key(),
            pq: self.pq.verifying_key(),
        }
    }

    pub fn sign_digest(
        &self,
        version: &str,
        target: &str,
        sha256: &[u8; 32],
    ) -> Result<String, Error> {
        let message = statement(version, target, sha256)?;
        let ed = self.ed.sign(&message);
        // Hedged (randomized) ML-DSA, so a fault or a weak nonce cannot leak the key.
        let pq = self
            .pq
            .expanded_key()
            .sign_randomized(&message, CONTEXT, &mut getrandom::SysRng)
            .map_err(|_| Error::Random)?;
        let mut bytes = ed.to_bytes().to_vec();
        bytes.extend_from_slice(&pq.encode());
        Ok(format!("{SIGNATURE_PREFIX}{}", b64().encode(bytes)))
    }

    pub fn sign(&self, version: &str, target: &str, artifact: &[u8]) -> Result<String, Error> {
        let digest: [u8; 32] = Sha256::digest(artifact).into();
        self.sign_digest(version, target, &digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed() -> SecretKey {
        SecretKey::from_seeds([7; 32], [9; 32])
    }

    fn flip(signature: &str, byte: usize) -> String {
        let mut bytes = unwrap_prefix(signature, SIGNATURE_PREFIX, "signature").unwrap();
        bytes[byte] ^= 1;
        format!("{SIGNATURE_PREFIX}{}", b64().encode(bytes))
    }

    #[test]
    fn signs_and_verifies() {
        let key = fixed();
        let sig = key.sign("1.2.3", "linux-x86_64", b"package bytes").unwrap();
        assert!(sig.starts_with(SIGNATURE_PREFIX));
        key.public()
            .verify("1.2.3", "linux-x86_64", b"package bytes", &sig)
            .unwrap();
    }

    #[test]
    fn binds_version_target_and_bytes() {
        let key = fixed();
        let public = key.public();
        let sig = key.sign("1.2.3", "linux-x86_64", b"package bytes").unwrap();
        for (version, target, bytes) in [
            ("1.2.4", "linux-x86_64", &b"package bytes"[..]),
            ("1.2.3", "windows-x86_64", b"package bytes"),
            ("1.2.3", "linux-x86_64", b"package bytez"),
        ] {
            assert_eq!(
                public.verify(version, target, bytes, &sig),
                Err(Error::Invalid)
            );
        }
    }

    #[test]
    fn both_halves_are_required() {
        let key = fixed();
        let public = key.public();
        let sig = key.sign("1.0.0", "t", b"x").unwrap();
        // A corrupted Ed25519 half (first 64 bytes) or ML-DSA half (the rest) must each fail alone.
        assert_eq!(
            public.verify("1.0.0", "t", b"x", &flip(&sig, 0)),
            Err(Error::Invalid)
        );
        assert_eq!(
            public.verify("1.0.0", "t", b"x", &flip(&sig, 63)),
            Err(Error::Invalid)
        );
        assert!(public
            .verify("1.0.0", "t", b"x", &flip(&sig, 64 + 10))
            .is_err());
        assert!(public
            .verify("1.0.0", "t", b"x", &flip(&sig, 64 + 3000))
            .is_err());
    }

    #[test]
    fn another_key_cannot_sign() {
        let other = SecretKey::from_seeds([1; 32], [2; 32]);
        let sig = other.sign("1.0.0", "t", b"x").unwrap();
        assert_eq!(
            fixed().public().verify("1.0.0", "t", b"x", &sig),
            Err(Error::Invalid)
        );
        // Mixing halves of two different valid signatures from two different keys also fails.
        let mine = fixed().sign("1.0.0", "t", b"x").unwrap();
        let (a, b) = (
            unwrap_prefix(&mine, SIGNATURE_PREFIX, "signature").unwrap(),
            unwrap_prefix(&sig, SIGNATURE_PREFIX, "signature").unwrap(),
        );
        let mut mixed = a[..64].to_vec();
        mixed.extend_from_slice(&b[64..]);
        let mixed = format!("{SIGNATURE_PREFIX}{}", b64().encode(mixed));
        assert_eq!(
            fixed().public().verify("1.0.0", "t", b"x", &mixed),
            Err(Error::Invalid)
        );
    }

    #[test]
    fn rejects_malformed_input() {
        let public = fixed().public();
        let sig = fixed().sign("1.0.0", "t", b"x").unwrap();
        for bad in [
            "",
            "bridge-pq-sig-v1:",
            "bridge-pq-sig-v1:!!!!",
            "bridge-pq-sig-v2:AAAA",
            &sig[..sig.len() - 4],
            &format!("{sig}AAAA"),
            &sig.replace("bridge-pq-sig-v1:", "bridge-pq-pub-v1:"),
        ] {
            assert!(
                matches!(
                    public.verify("1.0.0", "t", b"x", bad),
                    Err(Error::Malformed(_))
                ),
                "{bad:.40}"
            );
        }
        assert!(PublicKey::decode("bridge-pq-pub-v1:AAAA").is_err());
        assert!(PublicKey::decode(&public.encode().replace("pub", "sec")).is_err());
        assert!(SecretKey::decode("bridge-pq-sec-v1:AAAA").is_err());
    }

    #[test]
    fn statement_fields_cannot_inject_lines() {
        let key = fixed();
        for bad in ["", "1.0.0\nsha256=00", "a b", "x=y", "é"] {
            assert_eq!(key.sign(bad, "t", b"x"), Err(Error::Statement), "{bad:?}");
            assert_eq!(
                key.sign("1.0.0", bad, b"x"),
                Err(Error::Statement),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn keys_round_trip_and_are_stable() {
        let key = fixed();
        let again = SecretKey::decode(&key.encode()).unwrap();
        assert_eq!(key.public().encode(), again.public().encode());
        let public = PublicKey::decode(&key.public().encode()).unwrap();
        public
            .verify("1.0.0", "t", b"x", &key.sign("1.0.0", "t", b"x").unwrap())
            .unwrap();
        // Pins the key derivation and public-key encoding: changing either would silently orphan
        // every key already in use. SHA-256 of the encoded public key for seeds ([7;32], [9;32]).
        let digest = hex::encode(Sha256::digest(key.public().encode()));
        assert_eq!(
            digest,
            "6c7d1d5ed38bc03f0791b2e1631481272623d86975986a52e3cb1d7a3d443ade"
        );
    }

    #[test]
    fn generated_keys_differ() {
        let (a, b) = (
            SecretKey::generate().unwrap(),
            SecretKey::generate().unwrap(),
        );
        assert_ne!(a.encode(), b.encode());
    }

    #[test]
    fn signatures_are_randomized_but_both_verify() {
        let key = fixed();
        let (a, b) = (
            key.sign("1.0.0", "t", b"x").unwrap(),
            key.sign("1.0.0", "t", b"x").unwrap(),
        );
        assert_ne!(a, b, "ML-DSA signing is hedged with fresh randomness");
        key.public().verify("1.0.0", "t", b"x", &a).unwrap();
        key.public().verify("1.0.0", "t", b"x", &b).unwrap();
    }
}
