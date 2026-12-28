use super::*;
use chacha20poly1305::{
    aead::{Aead, AeadCore, OsRng},
    KeyInit, XChaCha20Poly1305 as Cipher,
};
use zeroize::Zeroizing;
fn seal(face: &Face, key: &[u8]) -> Result<Vec<u8>> {
    let nonce = Cipher::generate_nonce(&mut OsRng);
    let raw = Zeroizing::new(
        face.iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    let mut out = nonce.to_vec();
    out.extend(
        Cipher::new_from_slice(key)
            .ok()
            .context("key length")?
            .encrypt(&nonce, raw.as_slice())
            .ok()
            .context("encryption failed")?,
    );
    Ok(out)
}
fn open(data: &[u8], key: &[u8]) -> Result<Zeroizing<Face>> {
    ensure!(data.len() == 24 + 512 + 16, "bad template length");
    let raw = Zeroizing::new(
        Cipher::new_from_slice(key)
            .ok()
            .context("key length")?
            .decrypt((&data[..24]).into(), &data[24..])
            .ok()
            .context("invalid template or key")?,
    );
    let mut f = Zeroizing::new([0.; 128]);
    for (x, b) in f.iter_mut().zip(raw.as_chunks::<4>().0) {
        *x = f32::from_le_bytes(*b);
    }
    ensure!(
        (f.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 0.001,
        "invalid vector"
    );
    Ok(f)
}
use keyring::Entry;
use std::{io::Write, os::unix::fs::OpenOptionsExt};
pub fn restore(path: &Path, entry: &Entry) -> Result<Zeroizing<Face>> {
    let data = load(path)?;
    let key = Zeroizing::new(
        entry
            .get_secret()
            .context("GNOME Keyring key unavailable")?,
    );
    open(&data, &key)
}
pub fn save(path: &Path, entry: &Entry, f: &Face) -> Result<()> {
    let dir = fs::File::open(path.parent().unwrap())?;
    dir.try_lock()?;
    ensure!(!path.try_exists()?, "already enrolled");
    ensure!(
        matches!(entry.get_secret(), Err(keyring::Error::NoEntry)),
        "key exists or keyring unavailable"
    );
    let key = Zeroizing::new(Cipher::generate_key(&mut OsRng).to_vec());
    let data = seal(f, &key)?;
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(&data)?;
    file.sync_all()?;
    entry.set_secret(&key)?;
    let result = fs::hard_link(&temp, path);
    let _ = fs::remove_file(temp);
    if result.is_err() {
        let _ = entry.delete_credential();
    }
    result?;
    dir.sync_all()?;
    ensure!(&*restore(path, entry)? == f, "verification failed");
    Ok(())
}
use chacha20poly1305::aead::Payload;
use vision::Angles;
fn binding(anchor: &Face) -> Zeroizing<Vec<u8>> {
    let mut aad = Zeroizing::new(b"glance/angles.v1".to_vec());
    for x in anchor {
        aad.extend(x.to_le_bytes());
    }
    aad
}
fn validate_angles(anchor: &Face, angles: &Angles) -> Result<()> {
    for f in angles {
        ensure!(
            (f.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 0.001
                && f.iter().zip(anchor).map(|(x, y)| x * y).sum::<f32>() >= 0.53,
            "Invalid calibration or different enrollment"
        );
    }
    Ok(())
}
fn seal_angles(anchor: &Face, angles: &Angles, key: &[u8]) -> Result<Vec<u8>> {
    validate_angles(anchor, angles)?;
    let nonce = Cipher::generate_nonce(&mut OsRng);
    let mut data = nonce.to_vec();
    let raw = Zeroizing::new(
        angles
            .iter()
            .flatten()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>(),
    );
    let cipher = Cipher::new_from_slice(key).ok().context("key length")?;
    data.extend(
        cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: &raw,
                    aad: &binding(anchor),
                },
            )
            .ok()
            .context("Cannot encrypt calibration")?,
    );
    Ok(data)
}
fn open_angles(anchor: &Face, data: &[u8], key: &[u8]) -> Result<Zeroizing<Angles>> {
    ensure!(data.len() == 24 + 3 * 512 + 16, "Bad calibration length");
    let cipher = Cipher::new_from_slice(key).ok().context("key length")?;
    let raw = Zeroizing::new(
        cipher
            .decrypt(
                (&data[..24]).into(),
                Payload {
                    msg: &data[24..],
                    aad: &binding(anchor),
                },
            )
            .ok()
            .context("Invalid calibration or changed enrollment")?,
    );
    let mut poses = Zeroizing::new([[0.; 128]; 3]);
    for (x, b) in poses.iter_mut().flatten().zip(raw.as_chunks::<4>().0) {
        *x = f32::from_le_bytes(*b);
    }
    validate_angles(anchor, &poses)?;
    Ok(poses)
}
pub fn angles(path: &Path, entry: &Entry, anchor: &Face) -> Result<Option<Zeroizing<Angles>>> {
    let file = path.with_file_name("angles.v1");
    if !file.try_exists()? {
        return Ok(None);
    }
    let key = Zeroizing::new(entry.get_secret()?);
    Ok(Some(open_angles(anchor, &fs::read(file)?, &key)?))
}
pub fn save_angles(path: &Path, entry: &Entry, anchor: &Face, poses: &Angles) -> Result<()> {
    let dir = fs::File::open(path.parent().context("missing directory")?)?;
    dir.try_lock()?;
    let key = Zeroizing::new(entry.get_secret()?);
    ensure!(*open(&load(path)?, &key)? == *anchor, "Enrollment changed");
    let data = seal_angles(anchor, poses, &key)?;
    let tmp = path.with_file_name(format!("angles.tmp-{}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = (|| -> Result<()> {
        file.write_all(&data)?;
        file.sync_all()?;
        ensure!(
            *open_angles(anchor, &fs::read(&tmp)?, &key)? == *poses,
            "Calibration verification failed"
        );
        fs::rename(&tmp, path.with_file_name("angles.v1"))?;
        dir.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn poses_authenticated_and_bound() {
        let mut a = [0.; 128];
        a[0] = 1.;
        let mut b = [0.; 128];
        b[1] = 1.;
        let key = [3; 32];
        let mut blob = seal_angles(&a, &[a; 3], &key).unwrap();
        assert_eq!(*open_angles(&a, &blob, &key).unwrap(), [a; 3]);
        assert!(open_angles(&b, &blob, &key).is_err());
        assert!(open_angles(&a, &blob, &[5; 32]).is_err());
        assert!(open_angles(&a, &blob[..552], &key).is_err());
        assert!(open_angles(&a, &blob[..10], &key).is_err());
        blob[35] ^= 1;
        assert!(open_angles(&a, &blob, &key).is_err());
        assert!(seal_angles(&a, &[a, b, a], &key).is_err());
    }
    #[test]
    fn encrypted_roundtrip() {
        let mut face = [0f32; 128];
        face[0] = 1.;
        let key = [7; 32];
        let mut bytes = seal(&face, &key).unwrap();
        assert_ne!(bytes, seal(&face, &key).unwrap());
        assert_eq!(*open(&bytes, &key).unwrap(), face);
        assert!(open(&bytes, &[3; 32]).is_err());
        bytes[32] ^= 1;
        assert!(open(&bytes, &key).is_err());
        assert!(open(&[], &key).is_err());
    }
    #[test]
    #[ignore]
    fn real_keyring() {
        // Check a separate process can read the stored template, not just a cache.
        if let Ok(pid) = std::env::var("GLANCE_TEST_PARENT") {
            let entry = keyring::Entry::new("glance.integration.test", &pid).unwrap();
            let file = std::env::temp_dir().join(format!("glance-test-{pid}/face"));
            assert_eq!(restore(&file, &entry).unwrap()[1], 1.);
            return;
        }
        let entry = keyring::Entry::new("glance.integration.test", &std::process::id().to_string())
            .unwrap();
        let dir = std::env::temp_dir().join(format!("glance-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("face");
        let mut f = [0.; 128];
        f[1] = 1.;
        assert!(restore(&path, &entry).is_err());
        save(&path, &entry, &f).unwrap();
        assert!(save(&path, &entry, &f).is_err());
        assert_eq!(*restore(&path, &entry).unwrap(), f);
        assert!(angles(&path, &entry, &f).unwrap().is_none());
        save_angles(&path, &entry, &f, &[f; 3]).unwrap();
        assert_eq!(*angles(&path, &entry, &f).unwrap().unwrap(), [f; 3]);
        assert!(save_angles(&path, &entry, &f, &[[0.; 128]; 3]).is_err());
        assert_eq!(*angles(&path, &entry, &f).unwrap().unwrap(), [f; 3]);
        assert_eq!(*restore(&path, &entry).unwrap(), f);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "vault::tests::real_keyring"])
            .env("GLANCE_TEST_PARENT", std::process::id().to_string())
            .status();
        entry.delete_credential().unwrap();
        assert!(child.unwrap().success());
        assert!(restore(&path, &entry).is_err());
        assert!(matches!(entry.get_secret(), Err(keyring::Error::NoEntry)));
        fs::remove_dir_all(dir).unwrap();
    }
}
