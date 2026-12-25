//! What the kernel of macOS says about the machine, asked by name: the numbers and texts that
//! the program `sysctl` prints.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    io::{self, ErrorKind},
    ptr,
};

unsafe extern "C" {
    /// `sysctlbyname` of `sys/sysctl.h`.
    fn sysctlbyname(
        name: *const c_char,
        old: *mut c_void,
        old_bytes: *mut usize,
        new: *mut c_void,
        new_bytes: usize,
    ) -> c_int;
}

/// The longest answer that is read, in bytes. The numbers have eight at most, and the texts
/// asked for here are names.
const MAX_BYTES: usize = 1024;

/// The number the kernel keeps under `name`, such as `hw.memsize`.
///
/// # Errors
///
/// The kernel does not know the name, or what it keeps there is no number from zero on.
pub fn number(name: &CStr) -> io::Result<u64> {
    let bytes = answer(name)?;
    let four = <[u8; 4]>::try_from(bytes.as_slice()).map(i32::from_ne_bytes);
    let eight = <[u8; 8]>::try_from(bytes.as_slice()).map(i64::from_ne_bytes);
    let number = four.map(i64::from).or(eight).ok();
    number
        .and_then(|number| u64::try_from(number).ok())
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "the answer is no number"))
}

/// The text the kernel keeps under `name`, such as `machdep.cpu.brand_string`.
///
/// # Errors
///
/// The kernel does not know the name, or the text is longer than any it is asked for here.
pub fn text(name: &CStr) -> io::Result<String> {
    let bytes = answer(name)?;
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).trim().to_owned())
}

/// What the kernel answers for `name`, as it stands in its memory.
fn answer(name: &CStr) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0_u8; MAX_BYTES];
    let mut length = bytes.len();
    // SAFETY: `name` ends with a zero. `bytes` has room for the `length` bytes the call is told
    // it may fill in, and it writes into `length` how many it did. The null pointer and the
    // length of zero say that nothing is to be changed.
    let refused = unsafe {
        sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &raw mut length,
            ptr::null_mut(),
            0,
        ) != 0
    };
    if refused {
        return Err(io::Error::last_os_error());
    }
    bytes.truncate(length);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::{number, text};

    #[test]
    fn numbers_of_four_and_of_eight_bytes_and_texts_are_read() {
        let memory = number(c"hw.memsize").unwrap();
        assert!(memory > 1 << 30, "{memory} bytes");
        let cores = number(c"hw.logicalcpu").unwrap();
        assert!((1..=1024).contains(&cores), "{cores} cores");
        assert_eq!(text(c"kern.ostype").unwrap(), "Darwin");
        assert!(!text(c"machdep.cpu.brand_string").unwrap().is_empty());
    }

    #[test]
    fn a_name_the_kernel_does_not_know_and_a_text_as_a_number_are_errors() {
        assert!(number(c"hw.no_such_name").is_err());
        assert!(text(c"hw.no_such_name").is_err());
        assert!(number(c"kern.ostype").is_err());
    }
}
