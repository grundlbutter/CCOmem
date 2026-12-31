//! The key of a PC: ECDSA on the curve P-256, made and kept by Windows' own
//! key store for the current Windows user, and marked as not exportable.
//! Only the public half ever leaves the key store.

use crate::{check, wide_text, Error, Result};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{NTE_BAD_KEYSET, NTE_NO_MORE_ITEMS, STATUS_SUCCESS};
use windows_sys::Win32::Security::Cryptography::{
    BCryptDestroyKey, BCryptImportKeyPair, BCryptVerifySignature, NCryptCreatePersistedKey,
    NCryptDeleteKey, NCryptEnumKeys, NCryptExportKey, NCryptFinalizeKey, NCryptFreeBuffer,
    NCryptFreeObject, NCryptKeyName, NCryptOpenKey, NCryptOpenStorageProvider, NCryptSetProperty,
    NCryptSignHash, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALGORITHM,
    BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_KEY_HANDLE,
    MS_KEY_STORAGE_PROVIDER, NCRYPT_EXPORT_POLICY_PROPERTY, NCRYPT_HANDLE, NCRYPT_PERSIST_FLAG,
    NCRYPT_SILENT_FLAG,
};

/// The length of a public half as Windows writes it: a head of eight bytes,
/// then X and Y.
const BLOB: usize = 8 + 64;

/// The head of a public half as Windows writes it: the marker of an ECDSA
/// key on the curve P-256, then the length of one of its two numbers.
fn blob_head() -> [u8; 8] {
    let mut head = [0u8; 8];
    head[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_ne_bytes());
    head[4..].copy_from_slice(&32u32.to_ne_bytes());
    head
}

/// A hold on the key store or on one of its keys. Dropping it closes the hold.
struct Handle(NCRYPT_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a call that succeeded, and it is closed only here.
        let _nothing_to_do_if_it_fails = unsafe { NCryptFreeObject(self.0) };
    }
}

/// Memory the key store allocated for the caller. Dropping this frees it.
struct Buffer(*mut c_void);

impl Drop for Buffer {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // SAFETY: the pointer is what the key store allocated, and it is freed only here.
        let _nothing_to_do_if_it_fails = unsafe { NCryptFreeBuffer(self.0) };
    }
}

/// A public key that Windows holds for one check. Dropping it lets go of it.
struct PublicKey(BCRYPT_KEY_HANDLE);

impl Drop for PublicKey {
    fn drop(&mut self) {
        // SAFETY: the handle came from an import that succeeded, and it is closed only here.
        let _nothing_to_do_if_it_fails = unsafe { BCryptDestroyKey(self.0) };
    }
}

/// Opens Windows' own software key store.
fn open_store() -> Result<Handle> {
    let mut handle = 0;
    // SAFETY: `handle` is a place for the one handle the call writes, and the store's name is a constant ended by a zero.
    let status = unsafe { NCryptOpenStorageProvider(&mut handle, MS_KEY_STORAGE_PROVIDER, 0) };
    check("NCryptOpenStorageProvider", status)?;
    Ok(Handle(handle))
}

/// A key's name as the key store takes it: 16-bit units ended by a zero.
/// A name with a zero character in it would be cut there and so name another
/// key, and an empty name names none: both are refused.
fn wide_name(call: &'static str, name: &str) -> Result<Vec<u16>> {
    if name.is_empty() || name.contains('\0') {
        return Err(Error::Input { call });
    }
    Ok(name.encode_utf16().chain(Some(0)).collect())
}

/// Opens the current user's key of that name. `None` when there is none.
fn open_key(store: &Handle, name: &str) -> Result<Option<Handle>> {
    const CALL: &str = "NCryptOpenKey";
    let name = wide_name(CALL, name)?;
    let mut handle = 0;
    // SAFETY: the store is open, `handle` is a place for one handle, and `name` ends with a zero.
    let status =
        unsafe { NCryptOpenKey(store.0, &mut handle, name.as_ptr(), 0, NCRYPT_SILENT_FLAG) };
    if status == NTE_BAD_KEYSET {
        return Ok(None);
    }
    check(CALL, status)?;
    Ok(Some(Handle(handle)))
}

/// Reads the public half of a key: `04 || X || Y`. Fails for a key that is
/// not an ECDSA key on the curve P-256.
fn public_half(key: &Handle) -> Result<[u8; 65]> {
    const CALL: &str = "NCryptExportKey";
    let mut blob = [0u8; BLOB];
    let mut length = 0;
    // SAFETY: the key is open, `blob` is writable for the length given, and `length` is a place for one number.
    let status = unsafe {
        NCryptExportKey(
            key.0,
            0,
            BCRYPT_ECCPUBLIC_BLOB,
            null(),
            blob.as_mut_ptr(),
            BLOB as u32,
            &mut length,
            NCRYPT_SILENT_FLAG,
        )
    };
    check(CALL, status)?;
    if length as usize != BLOB || blob[..8] != blob_head() {
        return Err(Error::Answer { call: CALL });
    }
    let mut public = [0x04; 65];
    public[1..].copy_from_slice(&blob[8..]);
    Ok(public)
}

/// Removes a key from the key store.
fn remove(key: Handle) -> Result<()> {
    // SAFETY: the key is open. Windows closes the handle itself when the call succeeds, and only then.
    let status = unsafe { NCryptDeleteKey(key.0, NCRYPT_SILENT_FLAG) };
    // After a failure the handle is still open, and dropping `key` closes it.
    check("NCryptDeleteKey", status)?;
    std::mem::forget(key);
    Ok(())
}

/// The next key name of a listing, as 16-bit units. `None` at its end.
fn next_name(store: &Handle, place: &mut Buffer) -> Result<Option<Vec<u16>>> {
    const CALL: &str = "NCryptEnumKeys";
    let mut entry: *mut NCryptKeyName = null_mut();
    // SAFETY: the store is open, and `entry` and `place.0` are places for one pointer each.
    let status = unsafe {
        NCryptEnumKeys(
            store.0,
            null(),
            &mut entry,
            &mut place.0,
            NCRYPT_SILENT_FLAG,
        )
    };
    let buffer = Buffer(entry.cast());
    if status == NTE_NO_MORE_ITEMS {
        return Ok(None);
    }
    check(CALL, status)?;
    if entry.is_null() {
        return Err(Error::Answer { call: CALL });
    }
    // SAFETY: after a success `entry` points to one whole entry, which lives until `buffer` is dropped.
    let name = unsafe { (*entry).pszName };
    if name.is_null() {
        return Err(Error::Answer { call: CALL });
    }
    // SAFETY: the entry's name is a string ended by a zero, kept in the same memory as the entry.
    let units = unsafe { wide_text(name) };
    drop(buffer);
    Ok(Some(units))
}

/// A key in the key store of the current Windows user.
///
/// Dropping this value closes the program's hold on the key and nothing more:
/// the key stays in the store under its name until [`Key::delete`] removes it.
pub struct Key {
    // The order matters: fields are dropped from the top, and the hold on the
    // key is closed before the hold on the store it came from.
    key: Handle,
    _store: Handle,
    public: [u8; 65],
}

impl Key {
    /// Makes a new key under `name`. Fails when a key of that name is already
    /// there, so a key that is in use is not replaced.
    ///
    /// Windows looks for the name once, when the making starts. Two makings
    /// of one name that overlapped were seen to both succeed, and the key
    /// that was finished last stayed under the name. A caller that must rule
    /// this out puts random characters into the name.
    pub fn create(name: &str) -> Result<Key> {
        const CALL: &str = "NCryptCreatePersistedKey";
        let wide = wide_name(CALL, name)?;
        let store = open_store()?;
        let mut handle = 0;
        // SAFETY: the store is open, `handle` is a place for one handle, and both names end with a zero.
        let status = unsafe {
            NCryptCreatePersistedKey(
                store.0,
                &mut handle,
                BCRYPT_ECDSA_P256_ALGORITHM,
                wide.as_ptr(),
                0,
                0,
            )
        };
        check(CALL, status)?;
        let key = Handle(handle);
        // An export policy of zero: the private half may not leave the store in any form.
        let no_export = 0u32.to_ne_bytes();
        // SAFETY: the key is open, the property's name ends with a zero, and the value is readable for the 4 bytes given.
        let status = unsafe {
            NCryptSetProperty(
                key.0,
                NCRYPT_EXPORT_POLICY_PROPERTY,
                no_export.as_ptr(),
                no_export.len() as u32,
                NCRYPT_PERSIST_FLAG,
            )
        };
        check("NCryptSetProperty", status)?;
        // Up to here the key is only in memory. This call puts it into the store.
        // SAFETY: the key is open.
        let status = unsafe { NCryptFinalizeKey(key.0, NCRYPT_SILENT_FLAG) };
        check("NCryptFinalizeKey", status)?;
        match public_half(&key) {
            Ok(public) => Ok(Key {
                key,
                _store: store,
                public,
            }),
            Err(error) => {
                // A key that does not give its public half is of no use, so it
                // does not stay in the store. The first failure is the one reported.
                let _first_error_is_reported = remove(key);
                Err(error)
            }
        }
    }

    /// Opens the key that was made under `name`. `None` when there is none.
    pub fn open(name: &str) -> Result<Option<Key>> {
        let store = open_store()?;
        let Some(key) = open_key(&store, name)? else {
            return Ok(None);
        };
        let public = public_half(&key)?;
        Ok(Some(Key {
            key,
            _store: store,
            public,
        }))
    }

    /// The public half: the 65 bytes `04 || X || Y`.
    pub fn public(&self) -> [u8; 65] {
        self.public
    }

    /// Signs a SHA-256 hash. The answer is the 64 bytes `r || s`.
    pub fn sign(&self, digest: &[u8; 32]) -> Result<[u8; 64]> {
        const CALL: &str = "NCryptSignHash";
        let mut signature = [0u8; 64];
        let mut length = 0;
        // SAFETY: the key is open, `digest` is readable for its 32 bytes, `signature` is writable for its 64, and `length` is a place for one number.
        let status = unsafe {
            NCryptSignHash(
                self.key.0,
                null(),
                digest.as_ptr(),
                digest.len() as u32,
                signature.as_mut_ptr(),
                signature.len() as u32,
                &mut length,
                NCRYPT_SILENT_FLAG,
            )
        };
        check(CALL, status)?;
        if length as usize != signature.len() {
            return Err(Error::Answer { call: CALL });
        }
        Ok(signature)
    }

    /// Removes the key that was made under `name` from the key store, for
    /// good. `false` when there was none.
    pub fn delete(name: &str) -> Result<bool> {
        let store = open_store()?;
        match open_key(&store, name)? {
            Some(key) => remove(key).map(|()| true),
            None => Ok(false),
        }
    }

    /// The names of the current user's keys that start with `prefix`, so that
    /// a key that was left behind can be found.
    pub fn names(prefix: &str) -> Result<Vec<String>> {
        let store = open_store()?;
        let mut place = Buffer(null_mut());
        let mut names = Vec::new();
        while let Some(units) = next_name(&store, &mut place)? {
            // The store also holds keys of other programs. A name that is not
            // valid text is none of this program's, and is left out.
            match String::from_utf16(&units) {
                Ok(name) if name.starts_with(prefix) => names.push(name),
                _ => {}
            }
        }
        Ok(names)
    }
}

/// Whether `signature` (`r || s`) is the signature of `digest` under the
/// public key `public` (`04 || X || Y`), checked by Windows' own code.
///
/// Never an error: whatever is wrong, the answer is `false`.
pub fn verify(public: &[u8; 65], digest: &[u8; 32], signature: &[u8; 64]) -> bool {
    // The first byte says that X and Y follow in full. No other form is taken.
    if public[0] != 0x04 {
        return false;
    }
    let mut blob = [0u8; BLOB];
    blob[..8].copy_from_slice(&blob_head());
    blob[8..].copy_from_slice(&public[1..]);
    let mut handle = null_mut();
    // SAFETY: `handle` is a place for one handle, the blob's kind ends with a zero, and `blob` is readable for the length given.
    let status = unsafe {
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            null_mut(),
            BCRYPT_ECCPUBLIC_BLOB,
            &mut handle,
            blob.as_ptr(),
            BLOB as u32,
            0,
        )
    };
    if status != STATUS_SUCCESS {
        return false;
    }
    let key = PublicKey(handle);
    // SAFETY: the key was just imported, and `digest` and `signature` are readable for the lengths given.
    let status = unsafe {
        BCryptVerifySignature(
            key.0,
            null(),
            digest.as_ptr(),
            digest.len() as u32,
            signature.as_ptr(),
            signature.len() as u32,
            0,
        )
    };
    status == STATUS_SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{random, sha256};
    use windows_sys::core::PCWSTR;
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDH_P256_ALGORITHM, NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG,
    };

    /// The name of a key that a test makes. Dropping it deletes the key, so a
    /// test that fails leaves nothing in the key store.
    struct TestKey(String);

    impl TestKey {
        fn new() -> TestKey {
            let mut name = String::from("ccomem-test-");
            for byte in random(8).unwrap() {
                name.push_str(&format!("{byte:02x}"));
            }
            TestKey(name)
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = Key::delete(&self.0);
        }
    }

    fn digest() -> [u8; 32] {
        sha256(b"what a test signs").unwrap()
    }

    /// Makes a key straight through Windows, the way another program could:
    /// of the kind `algorithm`, with the export policy `policy`, and kept
    /// under `name`, or only in memory when there is no name.
    fn make_other(algorithm: PCWSTR, name: Option<&str>, policy: u32) -> (Handle, Handle) {
        let store = open_store().unwrap();
        let wide = name.map(|name| wide_name("a test", name).unwrap());
        let name = wide.as_ref().map_or(null(), |wide| wide.as_ptr());
        let mut handle = 0;
        // SAFETY: the store is open, `handle` is a place for one handle, and each name ends with a zero or is null.
        let status =
            unsafe { NCryptCreatePersistedKey(store.0, &mut handle, algorithm, name, 0, 0) };
        assert_eq!(status, 0);
        let key = Handle(handle);
        let policy = policy.to_ne_bytes();
        // SAFETY: the key is open, and the value is readable for the 4 bytes given.
        let status = unsafe {
            NCryptSetProperty(
                key.0,
                NCRYPT_EXPORT_POLICY_PROPERTY,
                policy.as_ptr(),
                4,
                NCRYPT_PERSIST_FLAG,
            )
        };
        assert_eq!(status, 0);
        // SAFETY: the key is open.
        let status = unsafe { NCryptFinalizeKey(key.0, NCRYPT_SILENT_FLAG) };
        assert_eq!(status, 0);
        (key, store)
    }

    /// Asks the key store for the private half of a key, as every program of
    /// the same Windows user can. Gives the call's answer and what it wrote.
    fn export_private(key: &Handle) -> (i32, [u8; 128]) {
        let mut blob = [0u8; 128];
        let mut length = 0;
        // SAFETY: the key is open, `blob` is writable for the length given, and `length` is a place for one number.
        let status = unsafe {
            NCryptExportKey(
                key.0,
                0,
                BCRYPT_ECCPRIVATE_BLOB,
                null(),
                blob.as_mut_ptr(),
                128,
                &mut length,
                NCRYPT_SILENT_FLAG,
            )
        };
        (status, blob)
    }

    #[test]
    fn the_private_half_cannot_be_exported() {
        // First that the question itself is asked rightly: a key in memory
        // that allows export gives its private half to this very call.
        let policy = NCRYPT_ALLOW_PLAINTEXT_EXPORT_FLAG;
        let (open_key, _store) = make_other(BCRYPT_ECDSA_P256_ALGORITHM, None, policy);
        let (status, blob) = export_private(&open_key);
        assert_eq!(status, 0);
        assert_ne!(blob, [0u8; 128]);

        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let (status, blob) = export_private(&key.key);
        assert_ne!(status, 0);
        assert_eq!(blob, [0u8; 128]);

        drop(key);
        let again = Key::open(&name.0).unwrap().unwrap();
        let (status, blob) = export_private(&again.key);
        assert_ne!(status, 0);
        assert_eq!(blob, [0u8; 128]);
    }

    #[test]
    fn a_key_of_another_kind_is_not_opened() {
        let name = TestKey::new();
        drop(make_other(BCRYPT_ECDH_P256_ALGORITHM, Some(&name.0), 0));
        assert_eq!(
            Key::open(&name.0).err(),
            Some(Error::Answer {
                call: "NCryptExportKey"
            })
        );
        assert_eq!(Key::names(&name.0), Ok(vec![name.0.clone()]));
        assert_eq!(Key::delete(&name.0), Ok(true));
        assert_eq!(Key::names(&name.0), Ok(vec![]));
    }

    #[test]
    fn a_new_key_signs_and_verifies() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let public = key.public();
        assert_eq!(public[0], 0x04);
        assert_ne!(public[1..33], [0u8; 32]);
        assert_ne!(public[33..], [0u8; 32]);
        let signature = key.sign(&digest()).unwrap();
        assert!(verify(&public, &digest(), &signature));
    }

    #[test]
    fn a_signature_fits_one_digest_only() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let signature = key.sign(&digest()).unwrap();
        let other = sha256(b"something else").unwrap();
        assert!(!verify(&key.public(), &other, &signature));
    }

    #[test]
    fn a_signature_fits_one_key_only() {
        let (first, second) = (TestKey::new(), TestKey::new());
        let signer = Key::create(&first.0).unwrap();
        let stranger = Key::create(&second.0).unwrap();
        assert_ne!(signer.public(), stranger.public());
        let signature = signer.sign(&digest()).unwrap();
        assert!(!verify(&stranger.public(), &digest(), &signature));
    }

    #[test]
    fn a_key_outlives_its_value() {
        let name = TestKey::new();
        let first = Key::create(&name.0).unwrap();
        let public = first.public();
        drop(first);
        let again = Key::open(&name.0).unwrap().unwrap();
        assert_eq!(again.public(), public);
        let signature = again.sign(&digest()).unwrap();
        assert!(verify(&public, &digest(), &signature));
    }

    #[test]
    fn a_deleted_key_is_gone() {
        let name = TestKey::new();
        drop(Key::create(&name.0).unwrap());
        assert_eq!(Key::delete(&name.0), Ok(true));
        assert!(Key::open(&name.0).unwrap().is_none());
        assert_eq!(Key::delete(&name.0), Ok(false));
    }

    #[test]
    fn a_key_can_be_deleted_while_open() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        assert_eq!(Key::delete(&name.0), Ok(true));
        drop(key);
        assert!(Key::open(&name.0).unwrap().is_none());
    }

    #[test]
    fn a_name_never_used_has_no_key() {
        let name = TestKey::new();
        assert!(Key::open(&name.0).unwrap().is_none());
        assert_eq!(Key::delete(&name.0), Ok(false));
    }

    #[test]
    fn a_key_is_never_replaced() {
        let name = TestKey::new();
        let first = Key::create(&name.0).unwrap();
        let refused = Key::create(&name.0).err().unwrap();
        assert!(matches!(
            refused,
            Error::Windows {
                call: "NCryptCreatePersistedKey",
                ..
            }
        ));
        let still = Key::open(&name.0).unwrap().unwrap();
        assert_eq!(still.public(), first.public());
    }

    #[test]
    fn names_finds_a_key_while_it_is_there() {
        let name = TestKey::new();
        assert_eq!(Key::names(&name.0), Ok(vec![]));
        drop(Key::create(&name.0).unwrap());
        assert_eq!(Key::names(&name.0), Ok(vec![name.0.clone()]));
        assert!(Key::names("ccomem-test-").unwrap().contains(&name.0));
        assert!(Key::names("").unwrap().contains(&name.0));
        assert_eq!(Key::delete(&name.0), Ok(true));
        assert_eq!(Key::names(&name.0), Ok(vec![]));
    }

    #[test]
    fn a_name_the_store_cannot_take_is_refused() {
        for name in ["", "ccomem-test-\0", "\0", "ccomem-test-a\0b"] {
            let unfit = |call| Some(Error::Input { call });
            assert_eq!(Key::create(name).err(), unfit("NCryptCreatePersistedKey"));
            assert_eq!(Key::open(name).err(), unfit("NCryptOpenKey"));
            assert_eq!(Key::delete(name).err(), unfit("NCryptOpenKey"));
        }
    }

    #[test]
    fn verify_refuses_what_is_not_a_key() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let signature = key.sign(&digest()).unwrap();
        let mut public = key.public();
        assert!(verify(&public, &digest(), &signature));
        public[0] = 0x05;
        assert!(!verify(&public, &digest(), &signature));
        assert!(!verify(&[0u8; 65], &digest(), &signature));
        assert!(!verify(&[0xff; 65], &digest(), &signature));
        let mut off_the_curve = [0u8; 65];
        off_the_curve[0] = 0x04;
        assert!(!verify(&off_the_curve, &digest(), &signature));
    }

    #[test]
    fn verify_refuses_what_is_not_a_signature() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let signature = key.sign(&digest()).unwrap();
        assert!(verify(&key.public(), &digest(), &signature));
        assert!(!verify(&key.public(), &digest(), &[0u8; 64]));
        assert!(!verify(&key.public(), &digest(), &[0xff; 64]));
    }

    #[test]
    fn one_changed_bit_fails() {
        let name = TestKey::new();
        let key = Key::create(&name.0).unwrap();
        let (public, digest) = (key.public(), digest());
        let signature = key.sign(&digest).unwrap();
        assert!(verify(&public, &digest, &signature));
        for place in 0..public.len() {
            let mut changed = public;
            changed[place] ^= 0x01;
            assert!(
                !verify(&changed, &digest, &signature),
                "public key, byte {place}"
            );
        }
        for place in 0..digest.len() {
            let mut changed = digest;
            changed[place] ^= 0x01;
            assert!(
                !verify(&public, &changed, &signature),
                "digest, byte {place}"
            );
        }
        for place in 0..signature.len() {
            let mut changed = signature;
            changed[place] ^= 0x01;
            assert!(
                !verify(&public, &digest, &changed),
                "signature, byte {place}"
            );
        }
    }
}
