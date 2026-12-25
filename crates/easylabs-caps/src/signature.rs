//! Checking a signature with the cryptography the operating system brings.
//!
//! The one kind of signature is ECDSA on the curve P-256 over a SHA-256 checksum. Keys and
//! signatures are plain numbers, the highest byte first: the public key is the point x and y,
//! the signature the pair r and s, each number 32 bytes long (the form of IEEE P1363, which
//! .NET writes). On Windows the check is that of `bcrypt.dll`, on macOS that of the framework
//! Security. Linux has no library every program can count on: whoever needs the check there asks
//! OpenSSL (`easylabs-update`).

use std::io;

/// The bytes of a public key: the numbers x and y of its point.
pub const P256_KEY_BYTES: usize = 64;

/// The bytes of a signature: the numbers r and s.
pub const P256_SIGNATURE_BYTES: usize = 64;

/// Whether `signature` is the signature of the owner of `key` for the text with the SHA-256
/// checksum `checksum`.
///
/// Only `Ok(true)` says so. An error means that nothing was checked. A Mac does not tell a
/// signature by somebody else from numbers that are none, or a key that is none: there each of
/// them can be `Ok(false)`.
///
/// # Errors
///
/// What the system answers for a key that is no point of the curve, and
/// [`io::ErrorKind::Unsupported`] on systems other than Windows and macOS.
pub fn verify_p256_sha256(
    key: &[u8; P256_KEY_BYTES],
    checksum: &[u8; 32],
    signature: &[u8; P256_SIGNATURE_BYTES],
) -> io::Result<bool> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        system::verify(key, checksum, signature)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (key, checksum, signature);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this system brings no check of signatures",
        ))
    }
}

/// The signature `numbers`, r and then s, in the form of X9.62: a list of two whole numbers in
/// DER, each without zeros in front but the one that keeps it from being a negative number.
#[cfg(any(target_os = "macos", test))]
fn der(numbers: &[u8; P256_SIGNATURE_BYTES]) -> Vec<u8> {
    const LIST: u8 = 0x30;
    const NUMBER: u8 = 0x02;
    let mut both = Vec::with_capacity(P256_SIGNATURE_BYTES + 6);
    for number in numbers.chunks(P256_SIGNATURE_BYTES / 2) {
        let zeros = number.iter().take_while(|byte| **byte == 0).count();
        let number = &number[zeros.min(number.len() - 1)..];
        let sign = &[0_u8][..usize::from(number[0] >= 0x80)];
        both.extend_from_slice(&[NUMBER, (sign.len() + number.len()) as u8]);
        both.extend_from_slice(sign);
        both.extend_from_slice(number);
    }
    // At most 70 bytes, so the length is one byte.
    let mut list = vec![LIST, both.len() as u8];
    list.append(&mut both);
    list
}

#[cfg(target_os = "macos")]
mod system {
    use super::{P256_KEY_BYTES, P256_SIGNATURE_BYTES, der};
    use std::{ffi::c_void, io, ptr};

    /// An object of CoreFoundation or of Security; null is none.
    type Object = *mut c_void;

    /// What a dictionary does with its keys, or with its values. Only the address counts here.
    #[repr(C)]
    struct CallBacks {
        _unused: [usize; 0],
    }

    /// The first byte of a point that is written with both of its numbers (X9.63).
    const WHOLE_POINT: u8 = 0x04;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFTypeDictionaryKeyCallBacks: CallBacks;
        static kCFTypeDictionaryValueCallBacks: CallBacks;
        fn CFRelease(object: Object);
        fn CFDataCreate(allocator: Object, bytes: *const u8, length: isize) -> Object;
        fn CFDictionaryCreate(
            allocator: Object,
            keys: *const Object,
            values: *const Object,
            count: isize,
            key_call_backs: *const CallBacks,
            value_call_backs: *const CallBacks,
        ) -> Object;
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecAttrKeyType: Object;
        static kSecAttrKeyTypeECSECPrimeRandom: Object;
        static kSecAttrKeyClass: Object;
        static kSecAttrKeyClassPublic: Object;
        static kSecKeyAlgorithmECDSASignatureDigestX962SHA256: Object;
        fn SecKeyCreateWithData(data: Object, attributes: Object, error: *mut Object) -> Object;
        fn SecKeyVerifySignature(
            key: Object,
            algorithm: Object,
            signed: Object,
            signature: Object,
            error: *mut Object,
        ) -> u8;
    }

    /// An object this program has to release.
    struct Owned(Object);

    impl Owned {
        /// `object`, which a call that makes one handed over; `what` it was to be.
        fn new(object: Object, what: &str) -> io::Result<Self> {
            if object.is_null() {
                return Err(io::Error::other(format!("the system made no {what}")));
            }
            Ok(Self(object))
        }

        fn data(bytes: &[u8]) -> io::Result<Self> {
            let length = isize::try_from(bytes.len()).map_err(io::Error::other)?;
            // SAFETY: the pointer leads to `length` bytes, which the call copies; the null
            // pointer asks for the usual allocator.
            let data = unsafe { CFDataCreate(ptr::null_mut(), bytes.as_ptr(), length) };
            Self::new(data, "data")
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: this value owns the object, which is not null, and is the last to use it.
            unsafe { CFRelease(self.0) };
        }
    }

    /// The public key whose point is `point`.
    fn import(point: &[u8; P256_KEY_BYTES]) -> io::Result<Owned> {
        let mut whole = vec![WHOLE_POINT];
        whole.extend_from_slice(point);
        let data = Owned::data(&whole)?;
        // SAFETY: the four are constant texts of the framework, there as long as the program.
        let (keys, values) = unsafe {
            (
                [kSecAttrKeyType, kSecAttrKeyClass],
                [kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeyClassPublic],
            )
        };
        // SAFETY: both lists hold two objects, which the dictionary keeps for itself by the call
        // backs for objects; the null pointer asks for the usual allocator.
        let attributes = unsafe {
            CFDictionaryCreate(
                ptr::null_mut(),
                keys.as_ptr(),
                values.as_ptr(),
                2,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
        };
        let attributes = Owned::new(attributes, "dictionary")?;
        // SAFETY: the data and the dictionary live until the call has returned; the null pointer
        // says that nobody wants to know more than that it failed.
        let key = unsafe { SecKeyCreateWithData(data.0, attributes.0, ptr::null_mut()) };
        Owned::new(key, "key of these numbers")
    }

    pub(super) fn verify(
        point: &[u8; P256_KEY_BYTES],
        checksum: &[u8; 32],
        signature: &[u8; P256_SIGNATURE_BYTES],
    ) -> io::Result<bool> {
        let key = import(point)?;
        let signed = Owned::data(checksum)?;
        let signature = Owned::data(&der(signature))?;
        // SAFETY: the three objects live until the call has returned, and the algorithm is a
        // constant text of the framework; the null pointer as above.
        let valid = unsafe {
            SecKeyVerifySignature(
                key.0,
                kSecKeyAlgorithmECDSASignatureDigestX962SHA256,
                signed.0,
                signature.0,
                ptr::null_mut(),
            )
        };
        Ok(valid != 0)
    }
}

#[cfg(windows)]
mod system {
    use super::{P256_KEY_BYTES, P256_SIGNATURE_BYTES};
    use std::{
        io,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{NTSTATUS, RtlNtStatusToDosError, STATUS_INVALID_SIGNATURE},
        Security::Cryptography::{
            BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
            BCRYPT_KEY_HANDLE, BCryptDestroyKey, BCryptImportKeyPair, BCryptVerifySignature,
        },
    };

    /// The bytes in front of the point in a key blob (`BCRYPT_ECCKEY_BLOB` of `bcrypt.h`):
    /// the kind of the key and the length of one number, four bytes each.
    const HEADER_BYTES: usize = 8;

    /// A key the system holds for this process.
    struct Key(BCRYPT_KEY_HANDLE);

    impl Key {
        fn import(point: &[u8; P256_KEY_BYTES]) -> io::Result<Self> {
            let mut blob = [0_u8; HEADER_BYTES + P256_KEY_BYTES];
            let (header, numbers) = blob.split_at_mut(HEADER_BYTES);
            header[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
            header[4..].copy_from_slice(&(P256_KEY_BYTES as u32 / 2).to_le_bytes());
            numbers.copy_from_slice(point);
            let mut key: BCRYPT_KEY_HANDLE = null_mut();
            // SAFETY: the algorithm is the pseudo-handle of ECDSA on P-256, which is always
            // valid; the kind of the blob is a constant text with a terminating zero; `key` is
            // valid and writable; `blob` is readable for exactly the length given.
            let status = unsafe {
                BCryptImportKeyPair(
                    BCRYPT_ECDSA_P256_ALG_HANDLE,
                    null_mut(),
                    BCRYPT_ECCPUBLIC_BLOB,
                    &raw mut key,
                    blob.as_ptr(),
                    blob.len() as u32,
                    0,
                )
            };
            if status < 0 {
                return Err(error_of(status));
            }
            Ok(Self(key))
        }
    }

    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the handle came from `BCryptImportKeyPair`, and nothing uses it after
            // this value. The answer says only whether it was a handle.
            let _ = unsafe { BCryptDestroyKey(self.0) };
        }
    }

    pub(super) fn verify(
        point: &[u8; P256_KEY_BYTES],
        checksum: &[u8; 32],
        signature: &[u8; P256_SIGNATURE_BYTES],
    ) -> io::Result<bool> {
        let key = Key::import(point)?;
        // SAFETY: the handle is open for as long as `key` lives; ECDSA takes no padding, so
        // that pointer is null; both texts are readable for exactly the lengths given.
        let status = unsafe {
            BCryptVerifySignature(
                key.0,
                null(),
                checksum.as_ptr(),
                checksum.len() as u32,
                signature.as_ptr(),
                signature.len() as u32,
                0,
            )
        };
        match status {
            0 => Ok(true),
            STATUS_INVALID_SIGNATURE => Ok(false),
            other => Err(error_of(other)),
        }
    }

    fn error_of(status: NTSTATUS) -> io::Error {
        // SAFETY: the function only maps one status code to another.
        let code = unsafe { RtlNtStatusToDosError(status) };
        io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::der;

    #[test]
    fn two_numbers_are_written_as_a_list_in_der() {
        // The first one begins like a negative number, the second one with zeros.
        let mut numbers = [0x11; 64];
        numbers[0] = 0x80;
        numbers[32..35].copy_from_slice(&[0, 0, 0x7f]);
        let list = der(&numbers);
        assert_eq!(list.len(), 2 + 2 + 33 + 2 + 30);
        assert_eq!(list[..6], [0x30, 67, 0x02, 33, 0, 0x80]);
        assert_eq!(list[37..40], [0x02, 30, 0x7f]);
        assert!(list[40..].iter().all(|byte| *byte == 0x11));
        // Nothing but zeros is the number zero, and the largest ones fit, too.
        assert_eq!(der(&[0; 64]), [0x30, 6, 0x02, 1, 0, 0x02, 1, 0]);
        let largest = der(&[0xff; 64]);
        assert_eq!(largest.len(), 72);
        assert_eq!(largest[..5], [0x30, 70, 0x02, 33, 0]);
    }
}
