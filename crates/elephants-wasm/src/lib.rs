//! Canonical JSON-IR WebAssembly boundary for `elephants-rs` (`adr:stateless-wasm-json-ir`).
//!
//! Exports a minimal pointer-width-safe linear-memory ABI (`elephants_alloc`,
//! `elephants_dealloc`, `elephants_dispatch`, `elephants_last_len`) with zero
//! JS bundler dependencies so Node, Bun, and Pi Roam plugins can instantiate
//! `elephants_wasm.wasm` directly in-process.

use std::alloc::{Layout, alloc, dealloc};
use std::slice;
use std::sync::atomic::{AtomicUsize, Ordering};

static LAST_LEN: AtomicUsize = AtomicUsize::new(0);

/// Allocates `len` bytes in linear memory for passing UTF-8 JSON input.
#[unsafe(no_mangle)]
pub extern "C" fn elephants_alloc(len: usize) -> *mut u8 {
    let size = len.max(1);
    let Ok(layout) = Layout::from_size_align(size, 1) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `size >= 1` and alignment is 1, satisfying `Layout` invariants.
    unsafe { alloc(layout) }
}

/// Frees a buffer previously allocated by [`elephants_alloc`] or returned by [`elephants_dispatch`].
///
/// # Safety
/// `ptr` must be either null or a pointer returned by [`elephants_alloc`] / [`elephants_dispatch`]
/// with the exact matching `len` and must not have been freed already.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn elephants_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    let size = len.max(1);
    if let Ok(layout) = Layout::from_size_align(size, 1) {
        // SAFETY: Upheld by caller contract.
        unsafe { dealloc(ptr, layout) };
    }
}

/// Returns the byte length of the UTF-8 JSON buffer produced by the most recent
/// [`elephants_dispatch`] call.
#[unsafe(no_mangle)]
pub extern "C" fn elephants_last_len() -> usize {
    LAST_LEN.load(Ordering::Acquire)
}

/// Dispatches a UTF-8 JSON [`elephants_core::IrRequest`] from `(ptr, len)` and
/// returns a pointer to the allocated UTF-8 JSON [`elephants_core::IrResponse`].
/// Read its length via [`elephants_last_len`] and free it with [`elephants_dealloc`].
///
/// # Safety
/// When `len > 0`, `ptr` must point to `len` readable bytes valid for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn elephants_dispatch(ptr: *const u8, len: usize) -> *mut u8 {
    let input_bytes = if ptr.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: Upheld by caller contract.
        unsafe { slice::from_raw_parts(ptr, len) }
    };

    let response = match std::str::from_utf8(input_bytes) {
        Ok(json) => elephants_core::dispatch_json(json),
        Err(err) => format!(r#"{{"status":"malformed_input","message":"invalid utf-8: {err}"}}"#),
    };

    let out_bytes = response.as_bytes();
    let out_len = out_bytes.len();
    let out_ptr = elephants_alloc(out_len);
    if out_ptr.is_null() {
        LAST_LEN.store(0, Ordering::Release);
        return std::ptr::null_mut();
    }
    // SAFETY: `out_ptr` is freshly allocated with at least `out_len` writable bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(out_bytes.as_ptr(), out_ptr, out_len);
    }
    LAST_LEN.store(out_len, Ordering::Release);
    out_ptr
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call_abi(req: &str) -> String {
        let in_ptr = elephants_alloc(req.len());
        // SAFETY: `in_ptr` holds `req.len()` writable bytes and returned buffer holds `out_len` UTF-8 bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(req.as_ptr(), in_ptr, req.len());
            let out_ptr = elephants_dispatch(in_ptr, req.len());
            let out_len = elephants_last_len();
            elephants_dealloc(in_ptr, req.len());
            let actual = std::str::from_utf8(slice::from_raw_parts(out_ptr, out_len))
                .expect("valid utf-8")
                .to_owned();
            elephants_dealloc(out_ptr, out_len);
            actual
        }
    }

    #[test]
    fn wasm_abi_matches_core_dispatch_json() {
        let req = r#"{"op":"resolve_path_access","plan":{"base_mode":"LiveWorkingTree","lower_layers":["/host/repo"],"upperdir":"/cow/s1","scratch_dir":"/scratch/s1","rules":[{"pattern":"src/**","access":"ReadWrite"},{"pattern":"tests/holdout/**","access":"Hidden"}],"overlays":[],"seal_vcs":true},"rel_path":".git/HEAD"}"#;
        let expected = elephants_core::dispatch_json(req);
        let actual = call_abi(req);
        assert_eq!(actual, expected);
        assert_eq!(actual, r#"{"status":"path_access","access":"Hidden"}"#);
    }
}
