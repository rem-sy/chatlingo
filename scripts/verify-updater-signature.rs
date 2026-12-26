use minisign_verify::{PublicKey, Signature};
use std::{env, fs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [public_key, signature, installer] = args.as_slice() else {
        return Err("usage: verify-updater-signature <public key> <signature> <installer>".into());
    };
    let public_key = PublicKey::decode(&fs::read_to_string(public_key)?)?;
    let signature = Signature::decode(&fs::read_to_string(signature)?)?;
    public_key.verify(&fs::read(installer)?, &signature, true)?;
    println!("Updater signature verified.");
    Ok(())
}
