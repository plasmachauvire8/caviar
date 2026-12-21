//! Coffre : Argon2id(PIN) -> XChaCha20-Poly1305, puis DPAPI (compte Windows).
//! Il faut donc à la fois le PIN et la session Windows de l'utilisateur.
use crate::engine::Mapping;
use crate::lang::tr;
use crate::trf;
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use zeroize::{Zeroize, Zeroizing};

pub struct Key {
    bytes: [u8; 32],
    salt: [u8; 16],
}
impl Drop for Key {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Sealed {
    salt: String,
    data: String,
}

impl Key {
    pub fn new(pin: &str) -> Result<Self, String> {
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|e| e.to_string())?;
        Self::derive(pin, salt)
    }

    fn derive(pin: &str, salt: [u8; 16]) -> Result<Self, String> {
        let mut bytes = [0; 32];
        // 64 Mio, 3 passes : lent exprès contre l'essai systématique des PIN.
        let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| e.to_string())?;
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(pin.as_bytes(), &salt, &mut bytes)
            .map_err(|e| e.to_string())?;
        Ok(Self { bytes, salt })
    }

    /// Le PIN est-il celui de cette clé ? Comparaison en temps constant.
    pub fn matches(&self, pin: &str) -> bool {
        Self::derive(pin, self.salt).is_ok_and(|k| k.bytes.iter().zip(&self.bytes).fold(0, |d, (a, b)| d | (a ^ b)) == 0)
    }

    pub fn open(&self, sealed: &Sealed) -> Result<Zeroizing<Vec<u8>>, OpenError> {
        let bad = |e: &str| OpenError::Unreadable(e.to_owned());
        let raw = B64.decode(&sealed.data).map_err(|_| bad(tr("données invalides")))?;
        let raw = dpapi(&raw, false).map_err(|_| bad(tr("lié à un autre compte Windows, ou abîmé")))?;
        if raw.len() < 24 {
            return Err(bad(tr("données tronquées")));
        }
        XChaCha20Poly1305::new((&self.bytes).into())
            .decrypt(XNonce::from_slice(&raw[..24]), &raw[24..])
            .map(Zeroizing::new)
            .map_err(|_| OpenError::WrongPin)
    }

    pub fn seal(&self, plain: &[u8]) -> Result<Sealed, String> {
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
        let cipher = XChaCha20Poly1305::new((&self.bytes).into());
        let mut data = nonce.to_vec();
        data.extend(cipher.encrypt(XNonce::from_slice(&nonce), plain).map_err(|_| tr("chiffrement impossible"))?);
        Ok(Sealed { salt: B64.encode(self.salt), data: B64.encode(dpapi(&data, true)?) })
    }
}

pub enum OpenError {
    WrongPin,
    /// Fichier abîmé, ou chiffré par un autre compte Windows : inutile de réessayer.
    Unreadable(String),
}

impl Sealed {
    pub fn open(&self, pin: &str) -> Result<(Key, Zeroizing<Vec<u8>>), OpenError> {
        let salt = B64.decode(&self.salt).ok().and_then(|s| s.try_into().ok());
        let salt = salt.ok_or_else(|| OpenError::Unreadable(tr("sel invalide").into()))?;
        let key = Key::derive(pin, salt).map_err(OpenError::Unreadable)?;
        let plain = key.open(self)?;
        Ok((key, plain))
    }
}

/// Chiffre pour le seul compte Windows courant (sans PIN).
pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, true)
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi(data, false)
}

/// Correspondances lues d'un fichier chiffré pour le compte Windows.
pub fn load_mapping(path: &Path) -> Result<Mapping, String> {
    let bad = |e: String| trf!("{name} : correspondances illisibles ({e})", name = path.display(), e = e);
    let raw = std::fs::read(path).map_err(|e| bad(e.to_string()))?;
    let plain = Zeroizing::new(unprotect(&raw).map_err(bad)?);
    serde_json::from_slice(&plain).map_err(|e| bad(e.to_string()))
}

/// Écriture puis renommage : une coupure ne laisse pas un fichier tronqué.
pub fn save_mapping(path: &Path, map: &Mapping) -> Result<(), String> {
    let failed = |e: std::io::Error| trf!("{name} : écriture impossible ({e})", name = path.display(), e = e);
    let json = Zeroizing::new(serde_json::to_vec(map).map_err(|e| e.to_string())?);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, protect(&json)?).map_err(failed)?;
    std::fs::rename(&tmp, path).map_err(failed)
}

fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let entropy = b"caviar.vault.1";
    let blob = |d: &[u8]| CRYPT_INTEGER_BLOB { cbData: d.len() as u32, pbData: d.as_ptr().cast_mut() };
    let (src, ent) = (blob(data), blob(entropy));
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    let ok = unsafe {
        if protect {
            CryptProtectData(&src, null(), &ent, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&src, null_mut(), &ent, null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 {
        return Err(format!("DPAPI : {}", std::io::Error::last_os_error()));
    }
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(v)
    }
}
