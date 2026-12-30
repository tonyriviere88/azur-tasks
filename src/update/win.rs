//! The two things Windows does for the updater: one HTTPS GET, and a SHA-256.
//!
//! `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` is the reason the first is WinHTTP and not a crate: it is
//! the machine's own proxy configuration — WPAD, a PAC script, whatever policy set — and the
//! certificates are the machine's store, so a laptop behind a corporate proxy reaches GitHub the
//! way its browser does. Redirects are WinHTTP's own business and are followed, which a release
//! asset needs (its URL answers with a redirect to a download host); the default policy never
//! follows one from `https` down to `http`.
//!
//! The hash is CNG's, where Azur Files uses the `sha2` crate. There that crate is already in the
//! graph through an archive format; here it would be a new dependency, and `bcrypt.dll` is on
//! every machine this runs on.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_LENGTH,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    BCRYPT_SHA256_ALG_HANDLE,
};

use super::split_url;
use crate::sys::util::wide;

/// A WinHTTP handle, closed when it goes. Declared session, connection, request, so they drop in
/// the reverse order, which is the order WinHTTP wants them closed in.
struct Internet(*mut c_void);

impl Drop for Internet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: a handle WinHTTP gave out, closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// What went wrong, in words where the error is one somebody could do something about.
fn failed(what: &str) -> String {
    // SAFETY: no preconditions.
    let code = unsafe { GetLastError() };
    match code {
        12002 => "GitHub did not answer in time".into(),
        12007 | 12029 => "Could not reach GitHub — no network, or a proxy in the way".into(),
        12175 => "The connection to GitHub could not be secured".into(),
        _ => format!("{what} failed (WinHTTP error {code})"),
    }
}

/// GET `url`, handing each chunk of the body to `sink` with the length the server announced.
pub(super) fn get(url: &str, accept: &str, sink: &mut super::Sink<'_>) -> Result<(), String> {
    let (host, port, path) =
        split_url(url).ok_or_else(|| format!("Not an https address: {url}"))?;
    // GitHub refuses a request with no agent.
    let product = crate::PRODUCT_NAME.replace(' ', "-");
    let agent = wide(&format!("{product}/{}", super::CURRENT));
    let host = wide(host);
    let path = wide(path);
    let headers = wide(&format!("Accept: {accept}\r\n"));

    // SAFETY: every string is null-terminated and outlives the call it is passed to; every handle
    // is checked before use and closed by `Internet`.
    unsafe {
        let session = Internet(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ));
        if session.0.is_null() {
            return Err(failed("WinHttpOpen"));
        }
        // Resolve, connect, send, and then each read: long enough for a slow proxy, short enough
        // that a dead network gives up while somebody is still looking at the badge.
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000);
        let connection = Internet(WinHttpConnect(session.0, host.as_ptr(), port, 0));
        if connection.0.is_null() {
            return Err(failed("WinHttpConnect"));
        }
        let request = Internet(WinHttpOpenRequest(
            connection.0,
            windows_sys::w!("GET"),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(failed("WinHttpOpenRequest"));
        }
        // `u32::MAX` is `-1L`: the headers are null-terminated and WinHTTP measures them.
        if WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 {
            return Err(failed("WinHttpSendRequest"));
        }
        if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(failed("WinHttpReceiveResponse"));
        }
        match number(&request, WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            Some(status) => return Err(format!("GitHub answered HTTP {status}")),
            None => return Err(failed("WinHttpQueryHeaders")),
        }
        let total = number(&request, WINHTTP_QUERY_CONTENT_LENGTH).map(u64::from);

        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ) == 0
            {
                return Err(failed("WinHttpReadData"));
            }
            if read == 0 {
                return Ok(());
            }
            sink(&buffer[..read as usize], total)?;
        }
    }
}

/// A header WinHTTP can give as a number: the status, the length.
fn number(request: &Internet, what: u32) -> Option<u32> {
    let mut value = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    // SAFETY: `value` is a `u32` and `len` says so.
    let ok = unsafe {
        WinHttpQueryHeaders(
            request.0,
            what | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut value as *mut u32).cast(),
            &mut len,
            null_mut(),
        )
    };
    (ok != 0).then_some(value)
}

/// A SHA-256 taken a chunk at a time.
pub(super) struct Sha256(*mut c_void);

impl Sha256 {
    pub(super) fn new() -> Result<Self, String> {
        let mut hash = null_mut();
        // SAFETY: the algorithm is one of CNG's pseudo-handles, which need no opening; a null
        // object buffer asks CNG to allocate its own.
        let status = unsafe {
            BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, null_mut(), 0, null(), 0, 0)
        };
        checked(status).map(|()| Self(hash))
    }

    pub(super) fn update(&mut self, chunk: &[u8]) -> Result<(), String> {
        for part in chunk.chunks(u32::MAX as usize) {
            // SAFETY: a live hash, and a buffer of the length given.
            checked(unsafe { BCryptHashData(self.0, part.as_ptr(), part.len() as u32, 0) })?;
        }
        Ok(())
    }

    /// The digest, in lower-case hex.
    pub(super) fn finish(self) -> Result<String, String> {
        let mut out = [0u8; 32];
        // SAFETY: a live hash, and SHA-256's own 32 bytes to put it in.
        checked(unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), out.len() as u32, 0) })?;
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    }
}

impl Drop for Sha256 {
    fn drop(&mut self) {
        // SAFETY: created by `new`, destroyed once.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

fn checked(status: i32) -> Result<(), String> {
    if status >= 0 {
        Ok(())
    } else {
        Err(format!("Could not check the download (0x{:08x})", status as u32))
    }
}
