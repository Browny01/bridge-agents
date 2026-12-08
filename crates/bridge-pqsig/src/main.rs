//! Release tool for Bridge's hybrid update signatures.
//!
//! ```text
//! bridge-pqsig keygen <secret-file> <public-file>
//! bridge-pqsig sign   --version X.Y.Z --target linux-x86_64 --artifact FILE     (key: $BRIDGE_PQ_SIGNING_KEY)
//! bridge-pqsig verify --pubkey STRING --version X.Y.Z --target T --artifact FILE --signature STRING
//! ```
//!
//! The secret key is read from the environment, never from an argument, so it cannot appear in
//! process listings or shell history.

use bridge_pqsig::{PublicKey, SecretKey};
use std::io::Write as _;
use std::process::ExitCode;

fn flag(args: &[String], name: &str) -> Result<String, String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
        .ok_or_else(|| format!("missing {name}"))
}

fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let (secret_path, public_path) = match (args.get(1), args.get(2)) {
                (Some(s), Some(p)) => (s, p),
                _ => return Err("usage: bridge-pqsig keygen <secret-file> <public-file>".into()),
            };
            let key = SecretKey::generate().map_err(|e| e.to_string())?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options
                .open(secret_path)
                .and_then(|mut f| f.write_all(key.encode().as_bytes()))
                .map_err(|e| {
                    format!("cannot create {secret_path} (it must not already exist): {e}")
                })?;
            std::fs::write(public_path, key.public().encode()).map_err(|e| e.to_string())?;
            println!(
                "Secret key written to {secret_path} (keep it private; store it as a CI secret)."
            );
            println!(
                "Public key written to {public_path}:\n{}",
                key.public().encode()
            );
            Ok(())
        }
        Some("sign") => {
            let secret = std::env::var("BRIDGE_PQ_SIGNING_KEY")
                .map_err(|_| "set BRIDGE_PQ_SIGNING_KEY".to_string())?;
            let key = SecretKey::decode(&secret).map_err(|e| e.to_string())?;
            let artifact = std::fs::read(flag(args, "--artifact")?).map_err(|e| e.to_string())?;
            let signature = key
                .sign(
                    &flag(args, "--version")?,
                    &flag(args, "--target")?,
                    &artifact,
                )
                .map_err(|e| e.to_string())?;
            println!("{signature}");
            Ok(())
        }
        Some("verify") => {
            let key = PublicKey::decode(&flag(args, "--pubkey")?).map_err(|e| e.to_string())?;
            let artifact = std::fs::read(flag(args, "--artifact")?).map_err(|e| e.to_string())?;
            key.verify(
                &flag(args, "--version")?,
                &flag(args, "--target")?,
                &artifact,
                &flag(args, "--signature")?,
            )
            .map_err(|e| e.to_string())?;
            println!("ok");
            Ok(())
        }
        _ => Err("usage: bridge-pqsig keygen | sign | verify".into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("bridge-pqsig: {message}");
            ExitCode::FAILURE
        }
    }
}
