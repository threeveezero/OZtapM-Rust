//! Encrypts the play records so they cannot be read or edited as text.
//!
//! Each file is sealed with XChaCha20-Poly1305, so any change to it is
//! detected. The key comes from a random secret made on this PC, which Windows
//! keeps tied to the player's Windows account. No offline game can stop a
//! determined expert who runs code as that user, but editing or copying the
//! files no longer works.

use std::fs;
use std::path::Path;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use sha2::{Digest, Sha256};

const HEADER: &[u8] = b"OZR1";
const NONCE: usize = 24;

#[cfg(windows)]
mod protect {
    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const Blob,
            name: *const u16,
            entropy: *const Blob,
            reserved: *mut u8,
            prompt: *mut u8,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const Blob,
            name: *mut *mut u16,
            entropy: *const Blob,
            reserved: *mut u8,
            prompt: *mut u8,
            flags: u32,
            output: *mut Blob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut u8) -> *mut u8;
    }

    const NO_UI: u32 = 1;

    fn run(data: &[u8], seal: bool) -> Option<Vec<u8>> {
        let input = Blob {
            len: u32::try_from(data.len()).ok()?,
            data: data.as_ptr().cast_mut(),
        };
        let mut output = Blob {
            len: 0,
            data: std::ptr::null_mut(),
        };
        let none = std::ptr::null_mut();
        // SAFETY: `input` describes `data`, which outlives the call and is only
        // read. On success Windows fills `output`, which is freed below.
        let ok = unsafe {
            if seal {
                CryptProtectData(&input, std::ptr::null(), std::ptr::null(), none, none, NO_UI, &mut output)
            } else {
                CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), none, none, NO_UI, &mut output)
            }
        };
        if ok == 0 || output.data.is_null() {
            return None;
        }
        // SAFETY: a successful call returned `len` bytes at `data`.
        let result = unsafe { std::slice::from_raw_parts(output.data, output.len as usize) }.to_vec();
        // SAFETY: the buffer came from Windows and is not used again.
        unsafe { LocalFree(output.data) };
        Some(result)
    }

    pub fn seal(data: &[u8]) -> Option<Vec<u8>> {
        run(data, true)
    }

    pub fn open(data: &[u8]) -> Option<Vec<u8>> {
        run(data, false)
    }
}

#[cfg(not(windows))]
mod protect {
    pub fn seal(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }

    pub fn open(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

#[derive(Clone)]
pub struct Vault {
    key: [u8; 32],
    /// True the first time, when older plain-text records may be imported.
    pub fresh: bool,
}

impl Vault {
    /// Load this PC's secret from `path`, creating it if there is none. An
    /// unreadable secret is never overwritten.
    pub fn open(path: &Path) -> Option<Self> {
        let (secret, fresh) = match fs::read(path) {
            Ok(stored) => (protect::open(&stored)?, false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut secret = vec![0u8; 32];
                getrandom::fill(&mut secret).ok()?;
                fs::create_dir_all(path.parent()?).ok()?;
                fs::write(path, protect::seal(&secret)?).ok()?;
                (secret, true)
            }
            Err(_) => return None,
        };
        let key = Sha256::new()
            .chain_update(b"oztapm-records-v1")
            .chain_update(&secret)
            .finalize()
            .into();
        Some(Self { key, fresh })
    }

    /// `owner` is bound to the file, so it cannot be moved to another account.
    pub fn seal(&self, owner: &str, text: &str) -> Option<Vec<u8>> {
        let mut nonce = [0u8; NONCE];
        getrandom::fill(&mut nonce).ok()?;
        let sealed = XChaCha20Poly1305::new(&self.key.into())
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: text.as_bytes(),
                    aad: owner.as_bytes(),
                },
            )
            .ok()?;
        Some([HEADER, &nonce, &sealed].concat())
    }

    pub fn unseal(&self, owner: &str, data: &[u8]) -> Option<String> {
        let data = data.strip_prefix(HEADER)?;
        if data.len() < NONCE {
            return None;
        }
        let (nonce, sealed) = data.split_at(NONCE);
        let plain = XChaCha20Poly1305::new(&self.key.into())
            .decrypt(
                XNonce::from_slice(nonce),
                Payload {
                    msg: sealed,
                    aad: owner.as_bytes(),
                },
            )
            .ok()?;
        String::from_utf8(plain).ok()
    }
}
